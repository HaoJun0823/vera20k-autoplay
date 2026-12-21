// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

use std::io::{BufRead, BufWriter, Write};
mod observer_stream;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use vera20k_authority::federation::{self, Mode};
use vera20k_authority::battle_view::{self, Scope};
use vera20k_authority::topology::{Grid, Viewport};
use vera20k_authority::live::{Intent, LiveFederation, PlayerEconomy, Presence, Refusal};
use vera20k_authority::federation::SeatKind;
use vera20k_authority::{Difficulty, LoadConfig, RunConfig, StopReason};
use vera20k_core::headless_scenario::SIM_TICK_MS;

const USAGE: &str = "vera20k-federation --map PATH [--map PATH ...] --ra2-dir DIR --out NEW_DIR
    [--instances N] [--computers N] [--workers N] [--ticks N]
    [--grid COLSxROWS --tile-size N [--tile-padding 8]] [--viewport U,V,W,H]
    [--control-smoke] [--stored-view-smoke] [--native-transfer-probe] [--native-async-probe] [--native-combat-proxy]
    [--joint-live-smoke | --joint-local | --joint-performance | --joint-observe] [--active-local]
    [--seed N] [--difficulty mixed|easy|normal|hard|vera] [--mode serial|parallel|strict|playable]
One map can be replicated into N fully independent skirmishes, or specify N maps.
All experimental region switches are off; every region has one passive local seat by default.
Defaults: 4 instances (one map), 29 computers/instance, 4 shared workers,
3000 committed frames, seed 24301 + region ID, hard, parallel.
Output directory must not exist. Optional grid places square native maps into
one logical lattice and exports final offline diagnostic entity cells; no
cross-region gameplay or authenticated view. Viewport defaults to whole grid.
--control-smoke uses active local seats, verifies trusted in-process routing
and owner admission, detaches clients, then waits for a bounded paced run.
Uses a small indexed view by default; --stored-view-smoke selects the old whole-grid view.
Requires a grid of at least two regions; use --ticks 60 for a short check.
--migration-smoke-only runs mock state machine, threaded transport and identity smoke without retail assets.
--native-adapter-smoke-only checks real native constructor eligibility and staged raw-state restore without retail assets.
--native-transfer-probe loads two disposable owner worlds; freeze/thaw and staged admission (no performance comparison).
--native-async-probe runs cancel/commit in two independently ticking disposable native owners; --ticks is a 16..1024 per-owner frame limit.
--joint-live-smoke starts all regular owner hosts and routes one native fixture across a seam and back.
--joint-local starts the same unbounded owners with a local coordinator console (not a graphical client).
--joint-performance times actual joint owners, bounded and unpaced, without migration or viewport demand.
--native-view (with --joint-observe) exports region 0 native view checkpoints.
--joint-observe writes bounded paced native entity observations to observer.jsonl for the local tactical viewer.
--mode strict requires every independent owner to commit the same frame; no shared-world interactions.
--mode playable runs the finite regional game; VERA20K_FEDERATION_PLAY_ADDR and
VERA20K_FEDERATION_PLAY_TOKEN opt into the paced local 11O view and order socket.
--active-local enables an active but unattended home seat for ordinary runs.
--fixed-ffa disables native competitive automatic alliances for the active one-owner reference;
playable mode always uses this Battle-derived FFA profile.
--serial-native-steps orders owner native steps (benchmark control); --activity-frames records committed traffic.
Both options require headless playable mode. --pressure-window START:END:INTERVAL:UNITS
optionally issues native AI travel orders (non-stock stress, requires activity).
--fixture-window handoff|march|pursuit:x|y:START:END:INTERVAL:UNITS creates controlled native entities
(headless only, requires activity, mutually exclusive with live pressure).";

fn run() -> Result<(), String> {
    if std::env::args().skip(1).eq(["--native-adapter-smoke-only".to_string()]) {
        return vera20k_authority::native_probe::run_constructor_smoke();
    }
    if std::env::args().skip(1).eq(["--migration-smoke-only".to_string()]) {
        for name in vera20k_authority::migration::run_mock_smoke()? {
            println!("migration_mock_passed {name}");
        }
        for name in vera20k_authority::migration_transport::run_transport_smoke()? {
            println!("migration_transport_passed {name}");
        }
        for name in vera20k_authority::identity::run_identity_smoke()? {
            println!("identity_mock_passed {name}");
        }
        return Ok(());
    }
    let managed=std::env::var_os("VERA20K_FEDERATION_PLAY_MANAGED").is_some();
    if managed && std::env::var_os("VERA20K_FEDERATION_PLAY_ADDR").is_none(){
        return Err("managed local launch requires playable address".into());
    }
    let mut maps = Vec::new();
    let mut retail = std::env::var_os("RA2_DIR").map(PathBuf::from);
    let mut output = None;
    let mut instances = None;
    let mut computers = 29usize;
    let mut workers = 4usize;
    let mut ticks = NonZeroU64::new(3000).unwrap();
    let mut seed = 24301u32;
    let mut difficulty = Difficulty::Hard;
    let mut mode = Mode::Parallel;
    let mut control_smoke = false;
    let mut stored_view_smoke = false;
    let mut native_probe = false;
    let mut native_async = false;
    let mut native_combat_proxy = false;
    let mut joint_smoke = false;
    let mut joint_local = false;
    let mut joint_performance = false;
    let mut joint_observe = false;
    let mut native_view = false;
    let mut active_local = false;
    let mut fixed_ffa = false;
    let mut serial_native = false;
    let mut activity = false;
    let mut pressure = None;
    let mut fixture:Option<vera20k_authority::playable::FixtureSpec> = None;
    let mut shape: Option<(u32, u32)> = None;
    let mut tile_size: Option<u32> = None;
    let mut tile_padding=0u32;
    let mut viewport: Option<Viewport> = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            println!("{USAGE}");
            return Ok(());
        }
        if flag == "--joint-live-smoke" {joint_smoke=true;continue;}
        if flag == "--joint-local" {joint_local=true;continue;}
        if flag == "--joint-performance" {joint_performance=true;continue;}
        if flag == "--joint-observe" {joint_observe=true;continue;}
        if flag == "--native-view" {native_view=true;continue;}
        if flag == "--active-local" {active_local=true;continue;}
        if flag == "--serial-native-steps" {serial_native=true;continue;}
        if flag == "--activity-frames" {activity=true;continue;}
        if flag == "--fixed-ffa" {fixed_ffa=true;continue;}
        if flag == "--control-smoke" {
            control_smoke = true;
            continue;
        }
        if flag == "--native-async-probe" {
            native_async = true;
            continue;
        }
        if flag == "--native-combat-proxy" {
            native_combat_proxy = true;
            continue;
        }
        if flag == "--native-transfer-probe" {
            native_probe = true;
            continue;
        }
        if flag == "--stored-view-smoke" {
            stored_view_smoke = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--fixture-window" => {fixture=Some(value.parse()?);}
            "--pressure-window" => {
                let v:Vec<u64>=value.split(':').map(str::parse).collect::<Result<_,_>>().map_err(|_|"invalid pressure window")?;
                if v.len()!=4||v[3]>32{return Err("pressure window: START:END:INTERVAL:UNITS".into());}
                pressure=Some(vera20k_authority::playable::Pressure{start:v[0],end:v[1],interval:v[2],units:v[3] as usize});
            }
            "--map" => maps.push(value),
            "--ra2-dir" => retail = Some(PathBuf::from(value)),
            "--out" => output = Some(PathBuf::from(value)),
            "--instances" => instances = Some(value.parse::<usize>().map_err(|_| "invalid instances")?),
            "--computers" => computers = value.parse().map_err(|_| "invalid computers")?,
            "--workers" => workers = value.parse().map_err(|_| "invalid workers")?,
            "--ticks" => ticks = value.parse().map_err(|_| "invalid ticks")?,
            "--seed" => seed = value.parse().map_err(|_| "invalid seed")?,
            "--difficulty" => difficulty = match value.as_str() {
                "mixed" => Difficulty::Mixed,
                "easy" => Difficulty::Easy,
                "normal" => Difficulty::Normal,
                "hard" => Difficulty::Hard,
                "vera" => Difficulty::Vera,
                _ => return Err("invalid difficulty".into()),
            },
            "--grid" => {
                let (cols, rows) = value.split_once('x').ok_or("grid must be COLSxROWS")?;
                shape = Some((cols.parse().map_err(|_| "invalid columns")?, rows.parse().map_err(|_| "invalid rows")?));
            }
            "--tile-padding" => tile_padding=value.parse().map_err(|_|"invalid tile-padding")?,
            "--tile-size" => tile_size = Some(value.parse().map_err(|_| "invalid tile-size")?),
            "--viewport" => {
                let v: Vec<u32> = value.split(',').map(str::parse).collect::<Result<_, _>>()
                    .map_err(|_| "viewport must be U,V,W,H")?;
                if v.len() != 4 || v[2] == 0 || v[3] == 0 {
                    return Err("viewport must be U,V,W,H with positive dimensions".into());
                }
                viewport = Some(Viewport { u: v[0], v: v[1], width: v[2], height: v[3] });
            }
            "--mode" => mode = match value.as_str() {
                "serial" => Mode::Serial,
                "parallel" => Mode::Parallel,
                "strict" => Mode::Strict,
                "playable" => Mode::Playable,
                _ => return Err("invalid mode".into()),
            },
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    let grid = match (shape, tile_size) {
        (Some((cols, rows)), Some(size)) => Some(if tile_padding==0{Grid::new(cols, rows, size)?}else{Grid::padded(cols,rows,size,tile_padding)?}),
        (None, None) => None,
        _ => return Err("--grid and --tile-size must be supplied together".into()),
    };
    if tile_padding!=0&&(grid.is_none()||mode!=Mode::Playable||!activity||managed||native_view||viewport.is_some()
        ||std::env::var_os("VERA20K_FEDERATION_PLAY_ADDR").is_some()){
        return Err("padding requires exclusive unpaced headless playable activity benchmark".into());
    }
    if viewport.is_some() && grid.is_none() {
        return Err("--viewport requires a grid".into());
    }
    let n = instances.unwrap_or_else(|| grid.map(Grid::count).unwrap_or(if maps.len() <= 1 { 4 } else { maps.len() }));
    if grid.is_some_and(|g| g.count() != n) {
        return Err("grid count must match instances".into());
    }
    if !(1..=32).contains(&n) || !(1..=119).contains(&computers)
        || !(1..=128).contains(&workers) || ticks.get() > 1_000_000
        || maps.is_empty() || (maps.len() != 1 && maps.len() != n)
        || seed.checked_add((n - 1) as u32).is_none()
    {
        return Err("invalid map count, instances, computers, workers, ticks or seed".into());
    }
    if (joint_smoke || joint_local || joint_performance || joint_observe) && ((joint_smoke as usize)+(joint_local as usize)+(joint_performance as usize)+(joint_observe as usize)>1 || native_probe || native_async
        || native_combat_proxy || control_smoke || stored_view_smoke || grid.is_none() || n<2
        || mode!=Mode::Parallel || viewport.is_some()) {
        return Err("joint mode requires exclusive parallel grid mode of >=2 regions, no viewport".into());
    }
    if native_combat_proxy && !native_async {return Err("--native-combat-proxy requires native async diagnostic".into());}
    if native_async && (native_probe || control_smoke || stored_view_smoke || grid.is_none() || n<2
        || mode!=Mode::Parallel || viewport.is_some()
        || !(vera20k_authority::native_probe::asynchronous::MIN_FRAMES..=vera20k_authority::native_probe::asynchronous::MAX_FRAMES).contains(&ticks.get())) {
        return Err("--native-async-probe requires exclusive parallel grid mode, >=2 regions, --ticks 16..1024, no viewport".into());
    }
    if native_probe && (control_smoke || stored_view_smoke || grid.is_none() || n<2 || mode!=Mode::Parallel || viewport.is_some()) {
        return Err("--native-transfer-probe needs grid of >=2 regions, no control smoke or viewport, parallel mode".into());
    }
    if stored_view_smoke && !control_smoke { return Err("--stored-view-smoke requires --control-smoke".into()); }
    if control_smoke && (grid.is_none() || n < 2 || mode != Mode::Parallel || viewport.is_some()) {
        return Err("--control-smoke requires a grid of >=2 regions, parallel mode and no viewport".into());
    }
    if managed && (joint_smoke||joint_local||joint_performance||joint_observe||native_probe||native_async||control_smoke
        ||mode!=Mode::Playable||std::env::var_os("VERA20K_FEDERATION_PLAY_WORLD_MAP").is_none()){
        return Err("managed local launch requires exclusive playable mode and original world map".into());
    }
    if std::env::var_os("VERA20K_FEDERATION_PLAY_ADDR").is_some() && mode!=Mode::Playable {
        return Err("playable socket requires --mode playable".into());
    }
    if mode==Mode::Playable && (grid.is_none() || computers>29 || n.checked_mul(computers+1).is_none_or(|count|count>120)) {
        return Err("11K playable identity mode requires grid, <=29 home AI and <=120 competitive seats".into());
    }
    if (serial_native || activity || pressure.is_some() || fixture.is_some()) && (mode!=Mode::Playable || managed
        || std::env::var_os("VERA20K_FEDERATION_PLAY_ADDR").is_some()
        || joint_smoke || joint_local || joint_performance || joint_observe || native_probe || native_async || control_smoke) {
        return Err("benchmark controls require exclusive headless playable mode".into());
    }
    if fixed_ffa && !(n == 1 && mode == Mode::Parallel && active_local
        && !joint_smoke && !joint_local && !joint_performance && !joint_observe
        && !native_probe && !native_async && !control_smoke) {
        return Err("--fixed-ffa requires an ordinary active-local single-owner parallel run (playable uses FFA automatically)".into());
    }
    let fixed_ffa = fixed_ffa || mode == Mode::Playable;
    if maps.len() == 1 {
        maps.resize(n, maps[0].clone());
    }
    let retail = retail.ok_or("set --ra2-dir or RA2_DIR")?;
    let output = output.ok_or("--out is required")?;
    std::fs::create_dir(&output).map_err(|e| format!("create {}: {e}", output.display()))?;
    vera20k_core::sim::parallel::worker_pool().num_threads(workers).build_global()
        .map_err(|e| format!("configure shared worker pool: {e}"))?;
    let loads = maps.into_iter().enumerate().map(|(region, map)| LoadConfig {
        retail_dir: retail.clone(), map, seed: seed + region as u32, computers: computers + usize::from(mode==Mode::Playable && region!=0), difficulty,
        passive_local: !(control_smoke || active_local || joint_performance || joint_observe || mode==Mode::Playable),
        fixed_ffa, region_flights: false, region_anims: false, region_events: false,
        region_receivers: false, region_damage: false, region_volley: false,
        region_actors: false, region_active: false, region_joint_crossings: false,
        region_joint_claims: false, region_buildings: false, region_planning: false,
        region_post: false, region_fused: false, region_occupancy: false, region_claims: false,
    }).collect();
    let config = RunConfig {
        tick_ms: NonZeroU32::new(SIM_TICK_MS).ok_or("invalid native tick")?,
        max_frames: Some(ticks), paced: control_smoke,
    };
    if native_view && !joint_observe {return Err("--native-view requires --joint-observe".into());}
    if joint_observe {
        return observer_stream::run(loads,grid.ok_or("grid required")?,RunConfig{paced:true,..config},&output,native_view);
    }
    if joint_smoke || joint_local {
        return run_joint_mode(loads,grid.ok_or("grid required")?,&output,joint_local);
    }
    if native_async {
        let report=vera20k_authority::native_probe::asynchronous::run(loads,grid.ok_or("grid required")?,ticks.get(),native_combat_proxy)?;
        let mut file=BufWriter::new(std::fs::File::create(output.join("native-probe.csv")).map_err(|e|e.to_string())?);
        writeln!(file,"scope,region,peer,tangent,depth,u,v,x,y,candidates,native_owner,native_id,tick,initial_health,after_health,retired,active_after_frame").map_err(|e|e.to_string())?;
        for (gate,peer,count,owner,id,tick,after,retired,active) in [
            (report.pair.source,report.pair.destination.region,report.source_candidates,&report.source_owner,
                report.source_id,report.source_retired_tick,0,true,false),
            (report.pair.destination,report.pair.source.region,report.destination_candidates,&report.destination_owner,
                report.destination_id,report.destination_active_tick,report.health,false,true)
        ] {
            writeln!(file,"disposable,{},{},{},{},{},{},{},{},{},\"{}\",{},{},{},{},{},{}",gate.region,peer,
                gate.tangent,gate.depth,gate.world.u,gate.world.v,gate.local.x,gate.local.y,count,
                owner.replace('"', "\"\""),id,tick,report.health,after,retired,active).map_err(|e|e.to_string())?;
        }
        file.flush().map_err(|e|e.to_string())?;
        let mut receipt=BufWriter::new(std::fs::File::create(output.join("native-async.csv")).map_err(|e|e.to_string())?);
        writeln!(receipt,"scope,source_id,restored_id,destination_id,discarded_id,source_frozen_tick,source_restored_tick,source_activation_ack_tick,source_retired_tick,destination_staged_tick,destination_active_tick,destination_finalized_tick,source_frames,destination_frames,first_wait_frames,destination_before_poll_frames,source_full,destination_full,health,facing,rank,cancelled,committed").map_err(|e|e.to_string())?;
        writeln!(receipt,"disposable,{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},true,true",
            report.source_id,report.restored_id,report.destination_id,report.discarded_id,
            report.source_frozen_tick,report.source_restored_tick,report.source_activation_ack_tick,report.source_retired_tick,
            report.destination_staged_tick,report.destination_active_tick,report.destination_finalized_tick,report.source_frames,report.destination_frames,
            report.first_wait_frames,report.destination_before_poll_frames,report.source_full,report.destination_full,
            report.health,report.facing,report.rank).map_err(|e|e.to_string())?;
        receipt.flush().map_err(|e|e.to_string())?;
        let mut route=BufWriter::new(std::fs::File::create(output.join("native-route.csv")).map_err(|e|e.to_string())?);
        writeln!(route,"scope,match_id,origin,serial,player,source_id,destination_region,destination_id,final_epoch").map_err(|e|e.to_string())?;
        writeln!(route,"disposable,1,{},{},0,{},{},{},{}",report.pair.source.region,report.global_serial,
            report.source_id,report.pair.destination.region,report.destination_id,report.final_epoch).map_err(|e|e.to_string())?;
        route.flush().map_err(|e|e.to_string())?;
        let mut movement=BufWriter::new(std::fs::File::create(output.join("native-movement.csv")).map_err(|e|e.to_string())?);
        writeln!(movement,"scope,region,source_id,start_x,start_y,gate_x,gate_y,movement_frames,facing").map_err(|e|e.to_string())?;
        writeln!(movement,"disposable,{},{},{},{},{},{},{},{}",report.pair.source.region,report.source_id,
            report.source_start.x,report.source_start.y,report.pair.source.local.x,report.pair.source.local.y,report.movement_frames,report.facing).map_err(|e|e.to_string())?;
        movement.flush().map_err(|e|e.to_string())?;
        let mut proxy=BufWriter::new(std::fs::File::create(output.join("native-proxy-house.csv")).map_err(|e|e.to_string())?);
        writeln!(proxy,"scope,player,source_region,destination_region,source_home,destination_home,proxy_house,country,houses_before,houses_after,wallet_zero,passive,owner_verified,sole_actor").map_err(|e|e.to_string())?;
        writeln!(proxy,"{},0,{},{},\"{}\",\"{}\",\"{}\",\"{}\",{},{},true,{},true,true",
            if report.foreign {"disposable_foreign"} else {"disposable_parking"},report.pair.source.region,report.pair.destination.region,
            report.source_owner.replace('"', "\"\""),report.destination_home.replace('"', "\"\""),
            report.destination_owner.replace('"', "\"\""),report.proxy_country.replace('"', "\"\""),
            report.houses_before,report.houses_before+1,!report.foreign).map_err(|e|e.to_string())?;
        proxy.flush().map_err(|e|e.to_string())?;
        if let Some(combat)=report.combat {
            let mut attack=BufWriter::new(std::fs::File::create(output.join("native-combat.csv")).map_err(|e|e.to_string())?);
            writeln!(attack,"scope,region,attacker,target,before,after,frames").map_err(|e|e.to_string())?;
            writeln!(attack,"disposable_foreign,{},{},{},{},{},{}",report.pair.destination.region,
                combat.attacker,combat.target,combat.before,combat.after,combat.frames).map_err(|e|e.to_string())?;
            attack.flush().map_err(|e|e.to_string())?;
        }
        println!("native_async_finished cancelled=true committed=true source_retired=true destination_active=true activation_before_retire=true scope=disposable");
        return Ok(());
    }
    if native_probe {
        let report=vera20k_authority::native_probe::run(loads,grid.ok_or("grid required")?)?;
        let mut file=BufWriter::new(std::fs::File::create(output.join("native-probe.csv")).map_err(|e|e.to_string())?);
        writeln!(file,"scope,region,peer,tangent,depth,u,v,x,y,candidates,native_owner,native_id,tick,initial_health,after_health,retired,active_after_frame").map_err(|e|e.to_string())?;
        for (gate,peer,count,owner,id,tick,health_after,retired,active) in [
            (report.pair.source,report.pair.destination.region,report.source_candidates,&report.source_owner,
                report.source_id,report.source_tick,0,true,false),
            (report.pair.destination,report.pair.source.region,report.destination_candidates,&report.destination_owner,
                report.destination_id,report.destination_tick,report.destination_health_after_frame,false,true)
        ] {
            writeln!(file,"disposable,{},{},{},{},{},{},{},{},{},\"{}\",{},{},{},{},{},{}", gate.region,peer,
                gate.tangent,gate.depth,gate.world.u,gate.world.v,gate.local.x,gate.local.y,count,
                owner.replace('"', "\"\""),id,tick,report.health,health_after,retired,active).map_err(|e|e.to_string())?;
        }
        file.flush().map_err(|e|e.to_string())?;
        let mut stage=BufWriter::new(std::fs::File::create(output.join("native-staging.csv")).map_err(|e|e.to_string())?);
        writeln!(stage,"scope,source_id,source_restored_id,source_frozen_tick,source_retired_tick,destination_discarded_id,destination_staged_id,destination_staged_tick,destination_active_tick,health,facing,rank,source_thaw,discard,staged_hidden").map_err(|e|e.to_string())?;
        writeln!(stage,"disposable,{},{},{},{},{},{},{},{},{},{},{},true,true,true",
            report.source_id,report.source_id,report.source_frozen_tick,report.source_tick,
            report.destination_discarded_id,report.destination_id,report.destination_staged_tick,
            report.destination_tick,report.health,report.facing,report.rank).map_err(|e|e.to_string())?;
        stage.flush().map_err(|e|e.to_string())?;
        println!("native_probe_finished source_retired=true destination_active=true scope=disposable");
        println!("native_staging_finished thaw=true discard=true staged_hidden=true scope=disposable");
        return Ok(());
    }
    if control_smoke {
        return run_control_smoke(loads, config, grid.ok_or("grid required")?, &output, stored_view_smoke);
    }
    println!("federation_start mode={mode:?} instances={n} computers_per_instance={computers} shared_workers={workers} ticks={ticks} seed={seed} difficulty={difficulty:?}");
    let report = if joint_performance {
        let (report,audit)=vera20k_authority::native_probe::joint::JointFederation::benchmark(loads,config,grid.ok_or("grid required")?)?;
        let mut file=BufWriter::new(std::fs::File::create(output.join("joint-benchmark-audit.csv")).map_err(|e|e.to_string())?);
        writeln!(file,"region,economy_captures,economy_last_frame,economy_skips,economy_work_us,view_captures,queued,rejected").map_err(|e|e.to_string())?;
        for a in audit {
            writeln!(file,"{},{},{},{},{},{},{},{}",a.region,a.economy_captures,a.economy_last_frame,a.economy_skips,a.economy_work_us,a.view_captures,a.queued,a.rejected).map_err(|e|e.to_string())?;
        }
        file.flush().map_err(|e|e.to_string())?;
        report
    } else if mode==Mode::Playable {
        // Explicit local GUI mode is paced; the existing performance path
        // remains unpaced and never captures client views.
        let address=std::env::var("VERA20K_FEDERATION_PLAY_ADDR").ok();
        let interactive=address.is_some();
        let match_id=if interactive{
            (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|e|e.to_string())?.as_nanos() as u64).max(1)
        }else{1};
        let (prepared,client)=vera20k_authority::playable::prepare_benchmark(loads,RunConfig{paced:interactive,..config},grid.ok_or("grid required")?,match_id,serial_native,activity,pressure,fixture)?;
        let _socket=if let Some(address)=address{
            if let Some(path)=std::env::var_os("VERA20K_FEDERATION_PLAY_WORLD_MAP"){
                let path=std::path::PathBuf::from(path);
                if std::fs::metadata(&path).map_err(|e|e.to_string())?.len()>32*1024*1024{
                    return Err("source map exceeds presentation limit".into());
                }
                let bytes=std::fs::read(path).map_err(|e|e.to_string())?;
                let ini=vera20k_core::rules::ini_parser::IniFile::from_bytes(&bytes).map_err(|e|e.to_string())?;
                let header=ini.section("Map").ok_or("missing source map header")?;
                let values:Vec<u32>=header.raw_value("Size").ok_or("missing source map Size")?.split(',')
                    .map(|v|v.trim().parse::<u32>().map_err(|_|"invalid source map Size"))
                    .collect::<Result<_,_>>()?;
                if values.len()!=4||values[0]!=0||values[1]!=0||values[2]!=values[3]
                    ||header.raw_value("Theater").is_none_or(|v|!v.eq_ignore_ascii_case("TEMPERATE")){
                    return Err("unsupported source map profile".into());
                }
                client.set_presentation_map(ini.content_hash(),values[2])?;
            }
            let address=address.parse().map_err(|_|"invalid playable loopback address")?;
            let token=std::env::var("VERA20K_FEDERATION_PLAY_TOKEN").map_err(|_|"missing playable token")?;
            let service=if managed{
                vera20k_authority::playable_socket::Service::start_managed(address,token,client.clone(),&output.join("commands.bin"))?
            }else{vera20k_authority::playable_socket::Service::start(address,token,client.clone())?};
            if managed{
                let stop=prepared.stop_handle();
                let parent=stop.clone();
                // Parent EOF also stops the local instance when its launcher
                // terminates abnormally. No network stop capability.
                std::thread::Builder::new().name("federation-parent-control".into()).spawn(move||{
                    for line in std::io::stdin().lock().lines(){
                        match line{Ok(line) if line.trim()!="stop"=>continue,_=>break,}
                    }
                    parent.request_stop();
                }).map_err(|e|e.to_string())?;
                let manifest=client.presentation_manifest()?;
                let [map,rules]=manifest.bootstrap_content().ok_or("missing bootstrap content")?;
                let focus=manifest.home_focus.ok_or("missing home focus")?;
                let ready=output.join("local-ready.txt");
                let temp=output.join("local-ready.tmp");
                let mut file=std::fs::File::create(&temp).map_err(|e|e.to_string())?;
                writeln!(file,"version={}\naddress={}\nsession={}\nmap_hash={}\nrules_hash={}\ncols={}\nrows={}\ntile_size={}\nfocus_u={}\nfocus_v={}",
                    manifest.version,service.address(),manifest.session,map,rules,manifest.cols,manifest.rows,manifest.tile_size,focus.u,focus.v)
                    .map_err(|e|e.to_string())?;
                file.sync_all().map_err(|e|e.to_string())?;drop(file);
                std::fs::rename(temp,ready).map_err(|e|e.to_string())?;
                let timeout=std::env::var("VERA20K_FEDERATION_PLAY_START_TIMEOUT").ok()
                    .map(|v|v.parse::<u64>().map_err(|_|"invalid startup timeout")).transpose()?.unwrap_or(180);
                if !(5..=600).contains(&timeout){return Err("startup timeout must be 5..600 seconds".into());}
                service.wait_for_start(std::time::Duration::from_secs(timeout),||stop.requested())?;
                println!("local_play_started session={match_id}");
            }
            Some(service)
        }else{None};
        let report=prepared.run()?;
        if managed{
            // This marker distinguishes normal server completion from a
            // transport failure while final CSV files are still being written.
            let temp=output.join("local-ended.tmp");
            std::fs::write(&temp,format!("session={}\nframe={}\n",match_id,client.committed()?)).map_err(|e|e.to_string())?;
            std::fs::rename(temp,output.join("local-ended.txt")).map_err(|e|e.to_string())?;
        }
        // Close the local socket before writing end-of-run diagnostics.
        drop(_socket);
        if activity {
            let mut rows=BufWriter::new(std::fs::File::create(output.join("strict-activity.csv")).map_err(|e|e.to_string())?);
            writeln!(rows,"frame,crossed,pursuit_started,pursuit_active,travel_active,combat_dispatched,impact_delivered,impact_unsupported,halo_partial,strategic_raids,income_applied,eliminated,pressure_candidates,pressure_queued,travel_rejected,travel_retried,impact_empty,impact_records,pressure_profiles,pressure_eligible,pressure_targeted,pressure_rearming,pressure_other_only,fixture_attempted,fixture_spawned,fixture_eligible,fixture_target_spawned,fixture_queued,fixture_crossed,fixture_attack_accepted,fixture_attack_latched").map_err(|e|e.to_string())?;
            for a in client.take_activity()? {
                writeln!(rows,"{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",a.frame,a.crossed,a.pursuit_started,a.pursuit_active,a.travel_active,a.combat_dispatched,a.impact_delivered,a.impact_unsupported,a.halo_partial,a.strategic_raids,a.income_applied,a.eliminated,a.pressure_candidates,a.pressure_queued,a.travel_rejected,a.travel_retried,a.impact_empty,a.impact_records,a.pressure_profiles,a.pressure_eligible,a.pressure_targeted,a.pressure_rearming,a.pressure_other_only,a.fixture_attempted,a.fixture_spawned,a.fixture_eligible,a.fixture_target_spawned,a.fixture_queued,a.fixture_crossed,a.fixture_attack_accepted,a.fixture_attack_latched).map_err(|e|e.to_string())?;
            }
            rows.flush().map_err(|e|e.to_string())?;
        }
        if fixture.is_some(){
            let mut file=BufWriter::new(std::fs::File::create(output.join("strict-fixture.csv")).map_err(|e|e.to_string())?);
            writeln!(file,"frame,source,destination,gate,source_x,source_y,dest_x,dest_y,source_arrived,source_status,dest_status,source_id,target_id,global_origin,global_serial,target_origin,target_serial,queued,crossed_frame,dest_id,attack_accepted,attack_latched,first_accepted_frame,first_latched_frame,source_diagnostics,handoff_status").map_err(|e|e.to_string())?;
            let fmt=|v:Option<u64>|v.map(|x|x.to_string()).unwrap_or_default();
            for a in client.take_fixture_attempts()?{
                let fields=vec![a.frame.to_string(),a.source.to_string(),a.destination.to_string(),a.gate.to_string(),
                    a.source_x.to_string(),a.source_y.to_string(),a.dest_x.to_string(),a.dest_y.to_string(),
                    a.source_arrived.to_string(),a.source_status.into(),a.dest_status.into(),fmt(a.source_id),fmt(a.target_id),
                    fmt(a.global.map(|id|id.origin as u64)),fmt(a.global.map(|id|id.serial)),
                    fmt(a.target_global.map(|id|id.origin as u64)),fmt(a.target_global.map(|id|id.serial)),
                    a.queued.to_string(),fmt(a.crossed_frame),fmt(a.dest_id),a.accepted.to_string(),a.latched.to_string(),
                    fmt(a.first_accepted_frame),fmt(a.first_latched_frame),a.source_diagnostics,a.handoff_status.into()];
                writeln!(file,"{}",fields.join(",")).map_err(|e|e.to_string())?;
            }
            file.flush().map_err(|e|e.to_string())?;
        }
        // Keep schema separate so older 12A/12B readers and logs remain valid.
        let mut travel=BufWriter::new(std::fs::File::create(output.join("travel-audit.csv")).map_err(|e|e.to_string())?);
        writeln!(travel,"metric,value").map_err(|e|e.to_string())?;
        for (metric,value) in client.travel_metrics()?{
            writeln!(travel,"{metric},{value}").map_err(|e|e.to_string())?;
        }
        travel.flush().map_err(|e|e.to_string())?;
        let mut seams=BufWriter::new(std::fs::File::create(output.join("seam-atlas.csv")).map_err(|e|e.to_string())?);
        writeln!(seams,"source,destination,paired_tangents,sampled_tangents,min_gap_lattice,max_gap_lattice,adjacent_pairs").map_err(|e|e.to_string())?;
        for (from,to,pairs,sampled,min,max,adjacent) in client.seam_metrics()?{
            writeln!(seams,"{from},{to},{pairs},{sampled},{min},{max},{adjacent}").map_err(|e|e.to_string())?;
        }
        seams.flush().map_err(|e|e.to_string())?;
        if tile_padding!=0{
            let mut crossing=BufWriter::new(std::fs::File::create(output.join("crossing-audit.csv")).map_err(|e|e.to_string())?);
            writeln!(crossing,"frame,global_origin,global_serial,source,destination,source_id,destination_id,source_x,source_y,destination_x,destination_y,source_u,source_v,destination_u,destination_v").map_err(|e|e.to_string())?;
            for c in client.take_crossings()?{
                writeln!(crossing,"{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                    c.frame,c.id.origin,c.id.serial,c.source.region,c.destination.region,c.source_id,c.destination_id,
                    c.source.local.x,c.source.local.y,c.destination.local.x,c.destination.local.y,
                    c.source.world.u,c.source.world.v,c.destination.world.u,c.destination.world.v).map_err(|e|e.to_string())?;
            }
            crossing.flush().map_err(|e|e.to_string())?;
        }
        let audit=client.audit()?;
        let mut file=BufWriter::new(std::fs::File::create(output.join("playable-audit.csv")).map_err(|e|e.to_string())?);
        writeln!(file,"global_committed,actors,native_admitted,native_refused,crossed,travel_rejected,travel_retried,combat_started,combat_ai_started,combat_cancelled,combat_dispatched,combat_latched,combat_refused,halo_partial,impact_emitted,impact_unsupported,impact_routed,impact_delivered,impact_empty,impact_records,impact_excluded,impact_retired,impact_unattributed,impact_pending,travel_projectile_wait_frames,impact_foreign_centers,credit_queued,credit_applied,credit_skipped,credit_pending,combat_rendezvous,combat_resumed,strategic_raids").map_err(|e|e.to_string())?;
        writeln!(file,"{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",audit.committed,audit.actors,audit.admitted,audit.refused,audit.crossed,audit.travel_rejected,audit.travel_retried,audit.combat_started,audit.combat_ai_started,audit.combat_cancelled,audit.combat_dispatched,audit.combat_latched,audit.combat_refused,audit.halo_partial,audit.impact_emitted,audit.impact_unsupported,audit.impact_routed,audit.impact_delivered,audit.impact_empty,audit.impact_records,audit.impact_excluded,audit.impact_retired,audit.impact_unattributed,audit.impact_pending,audit.travel_projectile_wait_frames,audit.impact_foreign_centers,audit.credit_queued,audit.credit_applied,audit.credit_skipped,audit.credit_pending,audit.combat_rendezvous,audit.combat_resumed,audit.strategic_raids).map_err(|e|e.to_string())?;
        file.flush().map_err(|e|e.to_string())?;
        let global=client.player_audit()?;
        let mut ledger=BufWriter::new(std::fs::File::create(output.join("global-player-audit.csv")).map_err(|e|e.to_string())?);
        writeln!(ledger,"frame,alive,eliminated,outcome,winner,outcome_frame,income_queued,income_applied,income_pending").map_err(|e|e.to_string())?;
        let (outcome,winner)=match global.outcome{
            vera20k_authority::playable::MatchOutcome::Running=>("running",String::new()),
            vera20k_authority::playable::MatchOutcome::Draw=>("draw",String::new()),
            vera20k_authority::playable::MatchOutcome::Winner(p)=>("winner",p.to_string()),
        };
        writeln!(ledger,"{},{},{},{},{},{},{},{},{}",global.frame,global.alive,global.eliminated,outcome,winner,
            global.outcome_frame.map(|f|f.to_string()).unwrap_or_default(),global.income_queued,global.income_applied,global.income_pending)
            .map_err(|e|e.to_string())?;
        ledger.flush().map_err(|e|e.to_string())?;
        let mut players=BufWriter::new(std::fs::File::create(output.join("global-players.csv")).map_err(|e|e.to_string())?);
        writeln!(players,"player,home,frame,cash,available,spent,score,kills,losses,holding_regions,holding_mask,eliminated,pending_income").map_err(|e|e.to_string())?;
        for p in client.final_player_states()?{
            writeln!(players,"{},{},{},{},{},{},{},{},{},{},{},{},{}",p.player,p.home,p.frame,p.cash,p.available,p.spent,p.score,p.kills,p.losses,
                p.holding_regions,p.holding_mask,p.eliminated,p.pending_income).map_err(|e|e.to_string())?;
        }
        players.flush().map_err(|e|e.to_string())?;
        report
    } else { federation::run_with_grid(loads, config, mode, grid)? };
    let elapsed = report.elapsed.as_secs_f64() * 1000.0;
    let total: u64 = report.regions.iter().map(|r| r.report.final_projection.committed_frames).sum();
    let all_completed = report.regions.iter().all(|r| {
        r.report.reason == StopReason::Limit
            && r.report.final_projection.committed_frames == ticks.get()
            && r.samples.len() as u64 == ticks.get()
    });
    let clean_local_stop=managed&&!report.regions.is_empty()&&report.regions.iter().all(|r|{
        r.report.reason==StopReason::Requested
            && r.report.final_projection.committed_frames==report.regions[0].report.final_projection.committed_frames
            && r.samples.len() as u64==r.report.final_projection.committed_frames
    });
    let write = || -> std::io::Result<()> {
        let mut directory = BufWriter::new(std::fs::File::create(output.join("seats.csv"))?);
        writeln!(directory, "global_id,region,local_slot,kind")?;
        for seat in &report.seats {
            writeln!(directory, "{},{},{},{:?}", seat.global_id, seat.region, seat.local_slot, seat.kind)?;
        }
        directory.flush()?;
        let mut summary = BufWriter::new(std::fs::File::create(output.join("regions.csv"))?);
        writeln!(summary, "region,reason,frames,world_tick,objects,hash,elapsed_ms")?;
        for r in &report.regions {
            let p = r.report.final_projection;
            writeln!(summary, "{},{:?},{},{},{},{:016x},{:.3}",
                r.region, r.report.reason, p.committed_frames, p.tick, p.objects,
                r.report.final_hash, r.elapsed.as_secs_f64() * 1000.0)?;
            let mut csv = BufWriter::new(std::fs::File::create(output.join(format!("region-{}.csv", r.region)))?);
            writeln!(csv, "tick,ms,host_ms,world_tick,objects")?;
            for s in &r.samples {
                writeln!(csv, "{},{:.3},{:.3},{},{}", s.frame, s.sim_work.as_secs_f64()*1000.0,
                    s.host_work.as_secs_f64()*1000.0, s.world_tick, s.objects)?;
            }
            csv.flush()?;
            if matches!(mode, Mode::Strict | Mode::Playable) {
                let mut sync = BufWriter::new(std::fs::File::create(output.join(format!("strict-sync-{}.csv", r.region)))?);
                writeln!(sync, "tick,wait_ms,pre_ms,phase_ms,post_ms,commit_ms,interval_ms,serial_wait_ms")?;
                for s in &r.samples {
                    writeln!(sync, "{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3}", s.frame, s.sync_wait.as_secs_f64()*1000.0,
                        s.pre_work.as_secs_f64()*1000.0,s.phase_wait.as_secs_f64()*1000.0,
                        s.post_work.as_secs_f64()*1000.0,s.commit_work.as_secs_f64()*1000.0,s.commit_interval.as_secs_f64()*1000.0,s.serial_wait.as_secs_f64()*1000.0)?;
                }
                sync.flush()?;
            }
        }
        summary.flush()?;
        if matches!(mode, Mode::Strict | Mode::Playable) {
            let mut global = BufWriter::new(std::fs::File::create(output.join("strict-commit.csv"))?);
            writeln!(global, "global_committed,owners")?;
            writeln!(global, "{},{}", report.regions[0].report.final_projection.committed_frames, report.regions.len())?;
            global.flush()?;
        }
        if let Some(grid) = report.grid {
            let view = viewport.unwrap_or_else(|| grid.world());
            let mut tiles = BufWriter::new(std::fs::File::create(output.join("topology.csv"))?);
            let mut entities = BufWriter::new(std::fs::File::create(output.join("viewport.csv"))?);
            let mut audit = BufWriter::new(std::fs::File::create(output.join("projection-audit.csv"))?);
            writeln!(tiles, "region,origin_u,origin_v,width,height,native_size")?;
            writeln!(entities, "region,local_id,world_tick,local_x,local_y,global_u,global_v")?;
            writeln!(audit, "region,world_tick,total_records,projectable,unprojectable,in_viewport")?;
            for r in &report.regions {
                let tile = grid.tile(r.region).expect("validated grid");
                writeln!(tiles, "{},{},{},{},{},{}", r.region, tile.u, tile.v, tile.width, tile.height, grid.size())?;
                let cells = r.cells.as_ref().expect("grid snapshot enabled");
                let (mut projectable, mut visible) = (0, 0);
                let tick = r.report.final_projection.tick;
                for e in cells {
                    if let Some(global) = grid.project(r.region, e.cell) {
                        projectable += 1;
                        if view.contains(global) {
                            visible += 1;
                            writeln!(entities, "{},{},{},{},{},{},{}", r.region, e.stable_id, tick,
                                e.cell.x, e.cell.y, global.u, global.v)?;
                        }
                    }
                }
                writeln!(audit, "{},{},{},{},{},{}", r.region, tick, cells.len(),
                    projectable, cells.len() - projectable, visible)?;
            }
            tiles.flush()?;
            entities.flush()?;
            audit.flush()?;
            let mut bounds = BufWriter::new(std::fs::File::create(output.join("viewport-bounds.csv"))?);
            writeln!(bounds, "u,v,width,height")?;
            writeln!(bounds, "{},{},{},{}", view.u, view.v, view.width, view.height)?;
            bounds.flush()?;
        }
        // Write the manifest last: a missing manifest denotes an incomplete run.
        let mut manifest = BufWriter::new(std::fs::File::create(output.join("run.csv"))?);
        writeln!(manifest, "mode,instances,shared_workers,seats,computers,ticks,elapsed_ms,total_frames,all_completed,scope,passive_local,diplomacy,native_schedule,activity_frames,pressure_window,fixture_window,tile_padding,native_tile_size")?;
        writeln!(manifest, "{mode:?},{n},{workers},{},{},{ticks},{elapsed:.3},{total},{all_completed},{},{},{},{},{},{},{},{},{}",
            report.seats.len(), report.seats.iter().filter(|s|s.kind==SeatKind::Computer).count(),
            if joint_performance {"joint_idle"} else if mode == Mode::Strict {"strict_independent"} else if managed {"managed_local_play"} else if mode == Mode::Playable {"strict_roster_identity"} else {"ordinary"}, !(active_local || joint_performance || mode == Mode::Playable), if fixed_ffa {"fixed_ffa"} else {"native"}, if serial_native {"serial_native"} else {"parallel_native"}, activity,pressure.map_or_else(||"none".to_string(),|p|format!("{}:{}:{}:{}",p.start,p.end,p.interval,p.units)),fixture.map_or_else(||"none".to_string(),|f|f.to_string()),tile_padding,grid.map_or(0,Grid::native_size))?;
        manifest.flush()
    };
    write().map_err(|e| format!("write benchmark output: {e}"))?;
    println!("federation_finished elapsed_ms={elapsed:.3} region_frames={total} all_completed={all_completed}");
    if !all_completed && !clean_local_stop {
        return Err("at least one region ended before the requested frame limit; inspect CSV".into());
    }
    Ok(())
}

/// Offline operator-only economy projection. Missing native House is a
/// distinct row, not zero funds.
fn write_economy(path: &Path, rows: &[PlayerEconomy]) -> std::io::Result<()> {
    let mut csv = BufWriter::new(std::fs::File::create(path)?);
    writeln!(csv, "player,region,slot,presence,frame,tick,present,cash,available,spent,score,defeated")?;
    for row in rows {
        write!(csv, "{},{},{},{:?},{},{},", row.seat.global_id, row.seat.region,
            row.seat.local_slot, row.presence, row.frame, row.tick)?;
        match row.wallet {
            Some(w) => writeln!(csv, "true,{},{},{},{},{}", w.cash,w.available,w.spent,w.score,w.defeated)?,
            None => writeln!(csv, "false,,,,,")?,
        }
    }
    csv.flush()
}

fn write_view(output: &Path, label: &str, view: &vera20k_authority::battle_view::Snapshot, players: &[vera20k_authority::live::Player]) -> std::io::Result<()> {
    let seat_map: std::collections::BTreeMap<_,_> = players.iter().map(|p|((p.seat.region,p.seat.local_slot),p.seat.global_id)).collect();
    let mut regions = BufWriter::new(std::fs::File::create(output.join(format!("view-{label}-regions.csv")))?);
    let mut entities = BufWriter::new(std::fs::File::create(output.join(format!("view-{label}-entities.csv")))?);
    writeln!(regions, "region,generation,frame,tick,total_slots,scanned,matched,rows,partial,lattice_positions,cell_queries,cell_members,air_members,cell_cap,air_cap")?;
    writeln!(entities, "region,generation,local_id,x,y,u,v,type_index,local_slot,global_player")?;
    for sample in &view.regions {
        let index = sample.index.unwrap_or_default();
        writeln!(regions, "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}", sample.region, sample.query.generation,
            sample.frame, sample.tick, sample.total_slots, sample.scanned, sample.matched, sample.rows.len(), sample.partial(),
            index.lattice_positions, index.cell_queries, index.cell_members, index.air_members, index.cell_cap, index.air_cap)?;
        for row in &sample.rows {
            let global=row.local_slot.map(|slot|seat_map.get(&(sample.region,slot)).copied()
                .ok_or_else(||std::io::Error::new(std::io::ErrorKind::InvalidData,"unknown native seat"))).transpose()?;
            writeln!(entities, "{},{},{},{},{},{},{},{},{},{}", sample.region, sample.query.generation,
                row.local_id, row.cell.x, row.cell.y, row.world.u, row.world.v, row.type_index,
                row.local_slot.map(|slot| slot.to_string()).unwrap_or_default(),global.map(|id|id.to_string()).unwrap_or_default())?;
        }
    }
    regions.flush()?;
    entities.flush()
}

/// Dump only the last captured and last consumed summaries, never history.
fn write_borders(output: &Path, reports: &[vera20k_authority::live::LiveRunReport]) -> Result<(), String> {
    let mut links = BufWriter::new(std::fs::File::create(output.join("border-links.csv")).map_err(|e| e.to_string())?);
    let mut rows = BufWriter::new(std::fs::File::create(output.join("border-entities.csv")).map_err(|e| e.to_string())?);
    writeln!(links,"owner,peer,captures,skipped_publishes,polls,busy_reads,updates,capture_ms,poll_ms,tx_frame,tx_tick,tx_lattice,tx_members,tx_rows,tx_partial,rx_frame,rx_tick,rx_lattice,rx_members,rx_rows,rx_partial").map_err(|e| e.to_string())?;
    writeln!(rows,"owner,peer,direction,source,destination,frame,tick,local_id,x,y,u,v,local_slot,type_index").map_err(|e| e.to_string())?;
    for (owner, report) in reports.iter().enumerate() {
        let border = report.border.as_ref().ok_or("missing border report")?;
        if border.region != owner { return Err("border report owner mismatch".into()); }
        for link in &border.links {
            let tx = link.last_capture.as_ref().ok_or("missing border capture")?;
            let rx = link.received.as_ref();
            let fields = |sample: &vera20k_authority::border::Summary| format!("{},{},{},{},{},{}",
                sample.frame,sample.tick,sample.lattice_positions,sample.cell_members,sample.rows.len(),sample.partial);
            writeln!(links,"{},{},{},{},{},{},{},{:.6},{:.6},{},{}",owner,link.peer,link.captures,
                link.skipped_publishes,link.polls,link.busy_reads,link.updates,
                link.capture_work.as_secs_f64()*1000.0,link.poll_work.as_secs_f64()*1000.0,
                fields(tx),rx.map(|sample| fields(sample)).unwrap_or_else(|| ",,,,,".into())).map_err(|e| e.to_string())?;
            for (direction, summary) in [("capture",Some(tx)),("received",rx)] {
                if let Some(summary) = summary {
                    for row in &summary.rows {
                        writeln!(rows,"{},{},{},{},{},{},{},{},{},{},{},{},{},{}",owner,link.peer,direction,
                            summary.source,summary.destination,summary.frame,summary.tick,row.local_id,row.cell.x,row.cell.y,
                            row.world.u,row.world.v,row.local_slot.map(|n| n.to_string()).unwrap_or_default(),row.type_index)
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
        }
    }
    links.flush().map_err(|e|e.to_string())?;
    rows.flush().map_err(|e|e.to_string())?;
    Ok(())
}

/// One deterministic pre-start ingress check followed by a detached run.
/// Distinguish coordinator refusal from actual owner admission counters.
fn run_control_smoke(loads: Vec<LoadConfig>, config: RunConfig, grid: Grid, output: &Path, stored_view: bool) -> Result<(), String> {
    // No native state is involved. Run once alongside the existing smoke.
    let cases = vera20k_authority::migration::run_mock_smoke()?;
    let mut migration = BufWriter::new(std::fs::File::create(output.join("migration-smoke.csv")).map_err(|e|e.to_string())?);
    writeln!(migration,"scenario,pass").map_err(|e|e.to_string())?;
    for case in cases { writeln!(migration,"{case},true").map_err(|e|e.to_string())?; }
    migration.flush().map_err(|e|e.to_string())?;
    let transport_cases=vera20k_authority::migration_transport::run_transport_smoke()?;
    let mut transport=BufWriter::new(std::fs::File::create(output.join("migration-transport-smoke.csv")).map_err(|e|e.to_string())?);
    writeln!(transport,"scenario,pass").map_err(|e|e.to_string())?;
    for case in transport_cases {writeln!(transport,"{case},true").map_err(|e|e.to_string())?;}
    transport.flush().map_err(|e|e.to_string())?;
    let identity_cases=vera20k_authority::identity::run_identity_smoke()?;
    let mut identity=BufWriter::new(std::fs::File::create(output.join("identity-smoke.csv")).map_err(|e|e.to_string())?);
    writeln!(identity,"scenario,pass").map_err(|e|e.to_string())?;
    for case in identity_cases {writeln!(identity,"{case},true").map_err(|e|e.to_string())?;}
    identity.flush().map_err(|e|e.to_string())?;
    let mut live = LiveFederation::prepare_with_borders(loads, config, grid)?;
    let initial_economy = live.operator_economy()?;
    write_economy(&output.join("economy-start.csv"), &initial_economy).map_err(|e| e.to_string())?;
    let mut roster = BufWriter::new(std::fs::File::create(output.join("control-roster.csv"))
        .map_err(|e| e.to_string())?);
    writeln!(roster, "player,region,slot,kind,native_house").map_err(|e| e.to_string())?;
    for p in live.players() {
        // CSV escaping for native House names.
        writeln!(roster, "{},{},{},{:?},\"{}\"", p.seat.global_id, p.seat.region,
                 p.seat.local_slot, p.seat.kind, p.native_house.replace('"', "\"\""))
            .map_err(|e| e.to_string())?;
    }
    roster.flush().map_err(|e| e.to_string())?;
    let local: Vec<_> = live.players().iter().filter(|p| p.seat.kind == SeatKind::Local)
        .map(|p| p.seat.global_id).collect();
    let ai = live.players().iter().find(|p| p.seat.kind == SeatKind::Computer)
        .ok_or("no AI seat")?.seat.global_id;
    if live.presence(local[0]) != Ok(Presence::Offline)
        || !matches!(live.attach(ai), Err(Refusal::ComputerSeat))
    {
        return Err("invalid initial presence or AI attach admission".into());
    }
    let first = live.attach(local[0]).map_err(|e| format!("attach region 0: {e:?}"))?;
    let second = live.attach(local[1]).map_err(|e| format!("attach region 1: {e:?}"))?;
    // Player-scoped query reads precisely its bound wallet, not AI or
    // another region's wallet. The diagnostic operator view is separate.
    let own = live.my_economy(&first)?;
    if own.seat.global_id != local[0] || own.presence != Presence::Attached
        || own.wallet != initial_economy[local[0]].wallet
    {
        return Err("player economy binding mismatch".into());
    }
    let initial = live.initial_entities(&first).map_err(|e| format!("{e:?}"))?;
    let starting = initial.iter().find(|e| matches!(e.type_name.as_str(), "AMCV" | "SMCV" | "PCV"))
        .or_else(|| initial.first()).ok_or("no starting local entity")?;
    let owned = starting.key;
    let focus = grid.project(owned.region, starting.cell).ok_or("starting entity is outside native lattice")?;
    let other = live.initial_entities(&second).map_err(|e| format!("{e:?}"))?
        .first().ok_or("no starting entity in region 1")?.key;
    if live.try_submit(&first, Intent::Stop { entity: other }) != Err(Refusal::WrongRegion) {
        return Err("cross-region actor was not refused".into());
    }
    let foreign = live.smoke_foreign_id(&second).map_err(|e| format!("{e:?}"))?
        .ok_or("no foreign entity for owner rejection test")?;
    live.detach(&first).map_err(|e| format!("{e:?}"))?;
    if live.my_economy(&first).is_ok() {
        return Err("stale session could read player economy".into());
    }
    let replacement = live.attach(local[0]).map_err(|e| format!("{e:?}"))?;
    if live.try_submit(&first, Intent::Stop { entity: owned }) != Err(Refusal::StaleSession) {
        return Err("stale session was not rejected".into());
    }
    // Exactly one native command admitted in worker 0, one forged local
    // identity queued in worker 1 but refused by its live ownership check.
    live.try_submit(&replacement, Intent::Stop { entity: owned })
        .map_err(|e| format!("queue valid stop: {e:?}"))?;
    live.try_submit(&second, Intent::Stop { entity: foreign })
        .map_err(|e| format!("queue foreign probe: {e:?}"))?;
    live.detach(&replacement).map_err(|e| format!("{e:?}"))?;
    live.detach(&second).map_err(|e| format!("{e:?}"))?;
    for player in local {
        if live.presence(player) != Ok(Presence::Offline) {
            return Err("player should be offline before release".into());
        }
    }
    let first_view = live.subscribe_viewport(grid.tile(0).ok_or("missing tile")?)?;
    // Small camera around a real starting unit. Clip to that region so
    // the other owner threads demonstrably perform zero viewport scans.
    let tile = grid.tile(owned.region).ok_or("missing starting tile")?;
    let small = tile.intersection(Viewport { u: focus.u.saturating_sub(24), v: focus.v.saturating_sub(24),
        width: 49, height: 49 }).ok_or("empty starting camera")?;
    let query = if stored_view { live.subscribe_viewport(grid.world())? }
        else { live.subscribe_indexed_viewport(small)? };
    let expected_regions: Vec<_> = (0..grid.count()).filter(|&r| grid.tile(r)
        .and_then(|t| t.intersection(query.rect)).is_some()).collect();
    std::fs::write(output.join("view-query.csv"), format!(
        "generation,scope,u,v,width,height\n{},{:?},{},{},{},{}\n", query.generation, query.scope,
        query.rect.u, query.rect.v, query.rect.width, query.rect.height)).map_err(|e| e.to_string())?;
    let pending = live.operator_view().ok_or("missing viewport")?;
    if query.generation <= first_view.generation || !pending.regions.is_empty() || pending.pending != expected_regions {
        return Err("viewport generation/pending mismatch".into());
    }
    live.start()?;
    // Diagnostic only: one bounded read loop on the coordinator, never an
    // acknowledgement or barrier for owners. Hold just one observed sample.
    let observed = loop {
        let view = live.operator_view().ok_or("missing live view")?;
        if !view.regions.is_empty() || live.all_stopped() { break view; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let reports = live.wait_with_economy()?;
    write_borders(output, &reports)?;
    let final_view = live.operator_view().ok_or("missing final view")?;
    if final_view.query != query || !final_view.pending.is_empty() || observed.query != query || observed.regions.is_empty() {
        return Err("viewport generation or final coverage mismatch".into());
    }
    write_view(output, "live", &observed,live.players()).map_err(|e| e.to_string())?;
    write_view(output, "final", &final_view,live.players()).map_err(|e| e.to_string())?;
    let mut view_stats = BufWriter::new(std::fs::File::create(output.join("view-stats.csv")).map_err(|e| e.to_string())?);
    writeln!(view_stats, "region,captures,skipped_reads,skipped_publishes,scanned,published_rows,total_capture_ms,max_capture_ms,indexed_captures,lattice_positions,cell_queries,cell_members,air_members,partial_captures")
        .map_err(|e| e.to_string())?;
    let final_economy = live.operator_economy()?;
    write_economy(&output.join("economy-final.csv"), &final_economy).map_err(|e| e.to_string())?;
    let mut telemetry = BufWriter::new(std::fs::File::create(output.join("economy-regions.csv"))
        .map_err(|e| e.to_string())?);
    writeln!(telemetry, "region,frame,tick,captures,skipped,total_capture_ms,max_capture_ms")
        .map_err(|e| e.to_string())?;
    let expected = config.max_frames.ok_or("smoke requires finite limit")?.get();
    let mut csv = BufWriter::new(std::fs::File::create(output.join("control-smoke.csv"))
        .map_err(|e| e.to_string())?);
    writeln!(csv, "region,reason,frames,tick,owner_admitted,owner_rejected,pass")
        .map_err(|e| e.to_string())?;
    let mut all_pass = true;
    for (region, report) in reports.iter().enumerate() {
        let p = report.run.final_projection;
        let eco = &report.economy;
        let expected_captures = 1 + expected/15 + if expected%15 != 0 { 1 } else { 0 };
        let economy_pass = eco.last.region == region && eco.last.frame == expected && eco.last.tick == p.tick
            && eco.captures == expected_captures && eco.skipped < eco.captures
            && eco.last.wallets.iter().all(Option::is_some);
        writeln!(telemetry, "{},{},{},{},{},{:.6},{:.6}", region, eco.last.frame, eco.last.tick,
            eco.captures, eco.skipped, eco.total_work.as_secs_f64()*1000.0,
            eco.max_work.as_secs_f64()*1000.0).map_err(|e| e.to_string())?;
        let view = &report.view;
        let expected_captures = expected / battle_view::INTERVAL
            + if expected % battle_view::INTERVAL != 0 { 1 } else { 0 };
        let selected = expected_regions.contains(&region);
        let view_pass = if selected {
            view.last.as_ref().is_some_and(|sample| sample.region == region
                && sample.query == query && sample.frame == expected && sample.tick == p.tick
                && sample.index.is_some() == (query.scope == Scope::Indexed))
                && view.captures == expected_captures && view.skipped_reads == 0
        } else {
            view.last.is_none() && view.captures == 0 && view.scanned == 0 && view.skipped_reads == 0
        };
        writeln!(view_stats, "{},{},{},{},{},{},{:.6},{:.6},{},{},{},{},{},{}", region, view.captures, view.skipped_reads,
            view.skipped_publishes, view.scanned, view.published_rows, view.total_work.as_secs_f64()*1000.0,
            view.max_work.as_secs_f64()*1000.0, view.indexed_captures, view.lattice_positions, view.cell_queries,
            view.cell_members, view.air_members, view.partial_captures).map_err(|e| e.to_string())?;
        let expected_admitted = if region == 0 { 1 } else { 0 };
        let expected_rejected = if region == 1 { 1 } else { 0 };
        let pass = report.run.reason == StopReason::Limit && p.committed_frames == expected
            && economy_pass && view_pass && p.queued_commands == expected_admitted && p.rejected_commands == expected_rejected;
        all_pass &= pass;
        writeln!(csv, "{},{:?},{},{},{},{},{}", region, report.run.reason, p.committed_frames,
                 p.tick, p.queued_commands, p.rejected_commands, pass).map_err(|e| e.to_string())?;
    }
    csv.flush().map_err(|e| e.to_string())?;
    telemetry.flush().map_err(|e| e.to_string())?;
    view_stats.flush().map_err(|e| e.to_string())?;
    println!("control_smoke_finished coordinator_checks=true all_regions_pass={all_pass}");
    if !all_pass {
        return Err("control smoke failed; inspect control-smoke.csv".into());
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("federation: {error}");
            ExitCode::FAILURE
        }
    }
}


// Standalone, opt-in coordinator. No client/render thread is used for RPC.
fn run_joint_mode(loads:Vec<LoadConfig>,grid:Grid,out:&Path,interactive:bool)->Result<(),String>{
    use vera20k_authority::identity::Route;
    use vera20k_authority::native_probe::joint::JointFederation;
    use vera20k_authority::topology::WorldCell;
    let config=RunConfig{tick_ms:NonZeroU32::new(SIM_TICK_MS).ok_or("invalid native tick")?,max_frames:None,paced:true};
    let mut joint=JointFederation::launch(loads,config,grid,1)?;
    let session=joint.attach()?;
    let mut roster=BufWriter::new(std::fs::File::create(out.join("joint-roster.csv")).map_err(|e|e.to_string())?);
    writeln!(roster,"player,region,local_slot,kind,native_house").map_err(|e|e.to_string())?;
    for p in joint.players(){
        writeln!(roster,"{},{},{},{:?},\"{}\"",p.seat.global_id,p.seat.region,p.seat.local_slot,p.seat.kind,p.native_house.replace('"',"\"\"")).map_err(|e|e.to_string())?;
    }
    roster.flush().map_err(|e|e.to_string())?;
    let mut routes=BufWriter::new(std::fs::File::create(out.join("joint-route.csv")).map_err(|e|e.to_string())?);
    writeln!(routes,"leg,match_id,origin,serial,player,epoch,region,native_id,u,v,health,stale_refused").map_err(|e|e.to_string())?;
    let mut record=|leg:&str,route:Route,cell:WorldCell,health:i32,stale:bool|->Result<(),String>{
        writeln!(routes,"{},{},{},{},{},{},{},{},{},{},{},{}",leg,route.id.match_id,route.id.origin,route.id.serial,route.player,
            route.epoch,route.native.region,route.native.local_id,cell.u,cell.v,health,stale).map_err(|e|e.to_string())?;
        routes.flush().map_err(|e|e.to_string())
    };
    if interactive{
        let mut route:Option<Route>=None;
        println!("joint_local_ready players={} regions={}; commands: seed PEER | move U V | status | quit",joint.players().len(),grid.count());
        for line in std::io::stdin().lock().lines(){
            let line=line.map_err(|e|e.to_string())?;
            let words:Vec<_>=line.split_whitespace().collect();
            match words.as_slice(){
                ["quit"]=>break,
                ["status"]=>println!("route={route:?} projections={:?} home_wallet={:?}",joint.projections(),joint.home_wallet(&session)?),
                ["seed",peer] if route.is_none()=>{
                    let r=joint.seed_vehicle(&session,peer.parse().map_err(|_|"invalid peer")?)?;
                    let (cell,health)=joint.inspect(&session,r.id,r.epoch)?;
                    record("seed",r,cell,health,false)?;route=Some(r);println!("seeded {r:?} at {cell:?}");
                }
                ["move",u,v]=>{
                    let old=route.ok_or("seed first")?;
                    let target=WorldCell{u:u.parse().map_err(|_|"invalid U")?,v:v.parse().map_err(|_|"invalid V")?};
                    let travel=joint.move_to(&session,old.id,old.epoch,target)?;
                    let r=travel.route;let (cell,health)=joint.inspect(&session,r.id,r.epoch)?;
                    let stale=r.epoch!=old.epoch && joint.route(&session,old.id,old.epoch).is_err();
                    record(if travel.rolled_back{"rollback"}else{"move"},r,cell,health,stale)?;
                    route=Some(r);println!("{travel:?} observed={cell:?} health={health}");
                }
                _=>println!("commands: seed PEER | move U V | status | quit"),
            }
        }
    }else{
        let peer=(1..grid.count()).find(|&r|joint.entry_target(0,r).is_some() && joint.entry_target(r,0).is_some()).ok_or("no bidirectional joint seam")?;
        let mut route=joint.seed_vehicle(&session,peer)?;
        let (cell,health)=joint.inspect(&session,route.id,route.epoch)?;
        record("seed",route,cell,health,false)?;
        for (leg,dest) in [("outbound",peer),("return",0)]{
            let target=joint.entry_target(route.native.region,dest).ok_or("missing seam")?;
            let old=route;
            let travel=joint.move_to(&session,old.id,old.epoch,target)?;
            if !travel.reached || travel.rolled_back{return Err(format!("joint {leg} rolled back"));}
            route=travel.route;
            let (observed,after)=joint.inspect(&session,route.id,route.epoch)?;
            let stale=joint.route(&session,old.id,old.epoch).is_err();
            if observed!=target || route.id!=old.id || route.epoch!=old.epoch+1 || route.native.region!=dest || !stale || health!=after {
                return Err(format!("joint {leg} postcommit proof failed"));
            }
            record(leg,route,observed,after,stale)?;
            if leg=="outbound" {
                let interior=joint.continuation_target(&session,route.id,route.epoch,0)?;
                let moved=joint.move_to(&session,route.id,route.epoch,interior)?;
                let (cell,after)=joint.inspect(&session,route.id,route.epoch)?;
                if !moved.reached || moved.rolled_back || moved.route!=route || cell!=interior || cell==observed || after!=health {
                    return Err("joint destination native continuation not proven".into());
                }
                record("inside",route,cell,after,false)?;
            }
        }
        joint.detach(&session)?;
        if joint.route(&session,route.id,route.epoch).is_ok(){return Err("detached joint session accepted".into());}
    }
    let reports=joint.shutdown()?;
    let mut regions=BufWriter::new(std::fs::File::create(out.join("joint-regions.csv")).map_err(|e|e.to_string())?);
    writeln!(regions,"region,reason,frames,tick,objects,total_work_us,max_frame_work_us").map_err(|e|e.to_string())?;
    for (region,r) in reports.iter().enumerate(){
        let run=r.run;let p=run.final_projection;
        writeln!(regions,"{},{:?},{},{},{},{},{}",region,run.reason,p.committed_frames,p.tick,p.objects,
            run.total_work.as_micros(),run.max_frame_work.as_micros()).map_err(|e|e.to_string())?;
    }
    regions.flush().map_err(|e|e.to_string())?;
    if !interactive{
        if reports.len()!=grid.count() || reports.iter().any(|r|r.run.reason!=StopReason::Requested || r.run.final_projection.committed_frames==0){
            return Err("joint smoke lost an owner or owner did not advance".into());
        }
        println!("joint_live_finished roundtrip=true stale_refused=true detached=true scope=live_fixture");
    }
    Ok(())
}
