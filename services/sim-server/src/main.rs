// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

use std::io::{BufWriter, Write};
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use vera20k_authority::{AuthorityHost, Difficulty, FrameSample, LoadConfig, RunConfig, load_skirmish};
use vera20k_core::headless_scenario::SIM_TICK_MS;

const USAGE: &str = "\
vera20k-server --map NAME --ra2-dir DIR [--computers 1..119] [--seed N]
    [--difficulty mixed|easy|normal|hard|vera] [--workers N] [--ticks N]
    [--tick-ms N] [--csv PATH] [--paced] [--passive-local] [--region-flights] [--region-anims] [--region-events] [--region-receivers] [--region-damage] [--region-volley] [--region-actors] [--region-active] [--region-joint-crossings] [--region-joint-claims] [--region-occupancy] [--region-claims] [--region-buildings] [--region-planning] [--region-post] [--region-fused]

Round 10b: standalone offline authority and optional benchmark CSV.
Defaults: computers=1, seed=24301, workers=6, ticks=3000, native default tick-ms.
--csv writes committed frame timings after the run (limit 1000000).\n--paced follows wall time; otherwise run as fast as possible. Local seat is
active unless --passive-local (headless benchmark-style).
--region-flights enables 64x64-cell worker-owned pure projectile flight only.
--region-anims commits pure shared animation clocks on leased region rows.
--region-events routes projectile terminal messages to ordered regional mailboxes (implies --region-flights).
--region-receivers observes actual AoE dispatch anchors and indexes large Ares MaxAffect packets.
--region-damage precomputes large stock AoE numeric recipes, with live validation.
--region-volley shares exact numeric recipes across prepared stock projectile turns.
--region-actors enables resident mission pages and regional local actor writes.
--region-active leases sparse active pose rows and bounds hot-region jobs (implies --region-actors).
--region-joint-crossings commits local infantry crossings with their ordered cell lists (implies --region-actors and --region-occupancy).
--region-joint-claims commits simple fresh claims with their actor rows (implies --region-actors and --region-claims).
--region-buildings enables certified idle Guard renewal and Rate dispatch (implies --region-actors).
--region-planning schedules existing scan/path-admission jobs by resident actor page (implies --region-actors).
--region-post enables worker commits of pure infantry action and unit facing (implies --region-actors).
--region-fused combines pure motion/post writes where no sound edge intervenes (implies --region-post).
--region-occupancy enables region-owned ordered cell lists and crossing mailboxes.
--region-claims enables raw occupation pages and atomic regional claim groups.
--stock-session DIR runs the original solo authority and writes oracle evidence.
--oracle-interval N selects native owner hash samples (default 15).
--stock-mode ID selects native Battle=1 (default) or FreeForAll=2.
--stock-probe-stop reserves one native local Stop order at frame 2.
--stock-roundtrip-at N audits all native entity rows at committed frontier N (before next frame).
--stock-namespace-probe DIR compares two creation lanes with a stock control (1..900 ticks, no timing).
--stock-handoff-probe DIR uses one stock bootstrap and an empty receiver (requires --ticks 1, executes zero frames).
--stock-map-probe DIR audits native map shards against one stock oracle (1..900 ticks).
--map-probe-cols N --map-probe-rows N --map-probe-halo N --map-probe-interval N configure the map correctness probe.
--stock-foot-probe DIR verifies actual native Foot crossings and map/route publication every committed frame (1..900 ticks).
--foot-probe-orders CSV (frame,id,x,y) or --foot-probe-auto-orders N (default 4).
--foot-probe-min-crossings N --foot-probe-min-command-crossings N (default 1 each); missing coverage fails the probe.
Foot probe shares map-probe cols/rows/halo; sampling interval is always one frame.
Stock oracle defaults to Original Hard AI, requires a new directory and cannot use --csv.
";

struct Args {
    load: LoadConfig,
    run: RunConfig,
    workers: usize,
    csv: Option<PathBuf>,
    stock_session: Option<PathBuf>,
    stock_namespace_probe: Option<PathBuf>,
    stock_handoff_probe: Option<PathBuf>,
    stock_map_probe: Option<PathBuf>,
    stock_foot_probe: Option<PathBuf>,
    foot_probe: vera20k_authority::native_foot_probe::FootProbeConfig,
    map_probe: vera20k_authority::native_map_probe::MapProbeConfig,
    oracle_interval: u64,
    stock_mode: i32,
    stock_probe_stop: bool,
    stock_roundtrip_at: Option<u64>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut map = None;
    let mut retail = std::env::var_os("RA2_DIR").map(PathBuf::from);
    let mut computers = 1;
    let mut difficulty = Difficulty::Mixed;
    let mut difficulty_explicit = false;
    let mut seed = 0x5eed;
    let mut workers = 6;
    let mut ticks = NonZeroU64::new(3000).unwrap();
    let mut tick_ms = NonZeroU32::new(SIM_TICK_MS).ok_or("invalid native default tick")?;
    let mut paced = false;
    let mut csv = None;
    let mut stock_session = None;
    let mut stock_namespace_probe = None;
    let mut stock_handoff_probe = None;
    let mut stock_map_probe = None;
    let mut stock_foot_probe = None;
    let mut foot_probe_orders = None;
    let mut foot_probe_auto_orders:Option<usize> = None;
    let mut foot_probe_min_crossings:Option<usize> = None;
    let mut foot_probe_min_command_crossings:Option<usize> = None;
    let mut map_probe_cols:Option<u16> = None;
    let mut map_probe_rows:Option<u16> = None;
    let mut map_probe_halo:Option<u16> = None;
    let mut map_probe_interval:Option<u64> = None;
    let mut oracle_interval = None;
    let mut stock_mode = None;
    let mut stock_probe_stop = false;
    let mut stock_roundtrip_at = None;
    let mut passive_local = false;
    let mut region_flights = false;
    let mut region_anims = false;
    let mut region_events = false;
    let mut region_receivers = false;
    let mut region_damage = false;
    let mut region_volley = false;
    let mut region_actors = false;
    let mut region_active = false;
    let mut region_joint_crossings = false;
    let mut region_joint_claims = false;
    let mut region_buildings = false;
    let mut region_planning = false;
    let mut region_post = false;
    let mut region_fused = false;
    let mut region_occupancy = false;
    let mut region_claims = false;
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("missing value for {flag}"));
        match flag.as_str() {
            "--stock-session" => stock_session = Some(PathBuf::from(value()?)),
            "--stock-namespace-probe" => stock_namespace_probe = Some(PathBuf::from(value()?)),
            "--stock-handoff-probe" => stock_handoff_probe = Some(PathBuf::from(value()?)),
            "--stock-map-probe" => stock_map_probe = Some(PathBuf::from(value()?)),
            "--stock-foot-probe" => stock_foot_probe = Some(PathBuf::from(value()?)),
            "--foot-probe-orders" => foot_probe_orders = Some(PathBuf::from(value()?)),
            "--foot-probe-auto-orders" => foot_probe_auto_orders = Some(value()?.parse().map_err(|_|"invalid Foot auto orders")?),
            "--foot-probe-min-crossings" => foot_probe_min_crossings = Some(value()?.parse().map_err(|_|"invalid Foot crossing minimum")?),
            "--foot-probe-min-command-crossings" => foot_probe_min_command_crossings = Some(value()?.parse().map_err(|_|"invalid Foot command crossing minimum")?),
            "--map-probe-cols" => map_probe_cols = Some(value()?.parse().map_err(|_|"invalid map-probe cols")?),
            "--map-probe-rows" => map_probe_rows = Some(value()?.parse().map_err(|_|"invalid map-probe rows")?),
            "--map-probe-halo" => map_probe_halo = Some(value()?.parse().map_err(|_|"invalid map-probe halo")?),
            "--map-probe-interval" => map_probe_interval = Some(value()?.parse().map_err(|_|"invalid map-probe interval")?),
            "--oracle-interval" => oracle_interval = Some(value()?.parse().map_err(|_| "invalid oracle interval")?),
            "--stock-mode" => stock_mode = Some(value()?.parse().map_err(|_| "invalid stock mode ID")?),
            "--stock-probe-stop" => stock_probe_stop = true,
            "--stock-roundtrip-at" => stock_roundtrip_at = Some(value()?.parse().map_err(|_| "invalid roundtrip frontier")?),
            "--map" => map = Some(value()?),
            "--ra2-dir" => retail = Some(PathBuf::from(value()?)),
            "--computers" => computers = value()?.parse().map_err(|_| "invalid computers")?,
            "--workers" => workers = value()?.parse().map_err(|_| "invalid workers")?,
            "--ticks" => ticks = value()?.parse().map_err(|_| "ticks must be positive")?,
            "--tick-ms" => tick_ms = value()?.parse().map_err(|_| "tick-ms must be positive")?,
            "--seed" => {
                let raw = value()?;
                seed = if let Some(hex) = raw.strip_prefix("0x") {
                    u32::from_str_radix(hex, 16)
                } else { raw.parse() }.map_err(|_| "invalid seed")?;
            }
            "--difficulty" => { difficulty_explicit = true; difficulty = match value()?.as_str() {
                "mixed" => Difficulty::Mixed,
                "easy" => Difficulty::Easy,
                "normal" => Difficulty::Normal,
                "hard" => Difficulty::Hard,
                "vera" => Difficulty::Vera,
                _ => return Err("invalid difficulty".into()),
            }; },
            "--paced" => paced = true,
            "--csv" => csv = Some(PathBuf::from(value()?)),
            "--passive-local" => passive_local = true,
            "--region-volley" => region_volley = true,
            "--region-damage" => region_damage = true,
            "--region-receivers" => region_receivers = true,
            "--region-events" => { region_flights = true; region_events = true; },
            "--region-anims" => region_anims = true,
            "--region-flights" => region_flights = true,
            "--region-actors" => region_actors = true,
            "--region-joint-claims" => { region_actors = true; region_claims = true; region_joint_claims = true; },
            "--region-joint-crossings" => { region_actors = true; region_occupancy = true; region_joint_crossings = true; },
            "--region-active" => { region_actors = true; region_active = true; },
            "--region-buildings" => { region_actors = true; region_buildings = true; },
            "--region-fused" => { region_actors = true; region_post = true; region_fused = true; },
            "--region-post" => { region_actors = true; region_post = true; },
            "--region-planning" => { region_actors = true; region_planning = true; },
            "--region-occupancy" => region_occupancy = true,
            "--region-claims" => region_claims = true,
            _ => return Err(format!("unknown argument {flag}")),
        }
    }
    if !(1..=119).contains(&computers) {
        return Err("--computers must be 1..=119".into());
    }
    if !(1..=128).contains(&workers) {
        return Err("--workers must be 1..=128".into());
    }
    if (stock_session.is_some() || stock_namespace_probe.is_some() || stock_handoff_probe.is_some() || stock_map_probe.is_some() || stock_foot_probe.is_some()) && !difficulty_explicit { difficulty = Difficulty::Hard; }
    if stock_namespace_probe.is_some() && (stock_session.is_some() || csv.is_some() || paced
        || stock_probe_stop || stock_roundtrip_at.is_some() || oracle_interval.is_some() || ticks.get()>900)
    {
        return Err("namespace probe requires separate unpaced correctness run with --ticks 1..900".into());
    }
    if stock_handoff_probe.is_some() && (stock_session.is_some() || stock_namespace_probe.is_some()
        || csv.is_some() || paced || stock_probe_stop || stock_roundtrip_at.is_some()
        || oracle_interval.is_some() || ticks.get()!=1)
    {
        return Err("handoff probe requires separate unpaced --ticks 1 (executes zero native frames)".into());
    }
    let map_probe=vera20k_authority::native_map_probe::MapProbeConfig{
        cols:map_probe_cols.unwrap_or(2),rows:map_probe_rows.unwrap_or(2),
        halo:map_probe_halo.unwrap_or(2),interval:map_probe_interval.unwrap_or(ticks.get()),
    };
    if stock_map_probe.is_none() && stock_foot_probe.is_none() && (map_probe_cols.is_some() || map_probe_rows.is_some()
        || map_probe_halo.is_some() || map_probe_interval.is_some())
    { return Err("map-probe options require --stock-map-probe or --stock-foot-probe".into()); }
    if stock_map_probe.is_some() && (stock_session.is_some() || stock_namespace_probe.is_some()
        || stock_handoff_probe.is_some() || csv.is_some() || paced || stock_probe_stop
        || stock_roundtrip_at.is_some() || oracle_interval.is_some() || ticks.get()>900
        || map_probe.cols==0 || map_probe.rows==0
        || u32::from(map_probe.cols)*u32::from(map_probe.rows)>1024
        || map_probe.halo>32 || map_probe.interval==0)
    { return Err("map probe requires separate bounded correctness run, valid layout and halo".into()); }
    if stock_foot_probe.is_none() && (foot_probe_orders.is_some() || foot_probe_auto_orders.is_some()
        || foot_probe_min_crossings.is_some() || foot_probe_min_command_crossings.is_some()) {
        return Err("Foot probe options require --stock-foot-probe".into());
    }
    if stock_foot_probe.is_some() && (stock_session.is_some() || stock_namespace_probe.is_some()
        || stock_handoff_probe.is_some() || stock_map_probe.is_some() || csv.is_some() || paced
        || stock_probe_stop || stock_roundtrip_at.is_some() || oracle_interval.is_some()
        || map_probe_interval.is_some_and(|n|n!=1) || ticks.get()>900 || map_probe.cols==0 || map_probe.rows==0
        || u32::from(map_probe.cols)*u32::from(map_probe.rows)>1024 || map_probe.halo>32
        || foot_probe_auto_orders.is_some_and(|n|n>128)
        || (foot_probe_orders.is_some()&&foot_probe_auto_orders.is_some_and(|n|n!=0))) {
        return Err("Foot probe requires separate bounded per-frame correctness run and one order source".into());
    }
    let foot_probe=vera20k_authority::native_foot_probe::FootProbeConfig{
        cols:map_probe.cols,rows:map_probe.rows,halo:map_probe.halo,
        auto_orders:foot_probe_auto_orders.unwrap_or(if foot_probe_orders.is_some(){0}else{4}),
        orders:foot_probe_orders,
        min_crossings:foot_probe_min_crossings.unwrap_or(1),
        min_command_crossings:foot_probe_min_command_crossings.unwrap_or(1),
    };
    if (stock_probe_stop || stock_roundtrip_at.is_some() || oracle_interval.is_some()
        || (stock_mode.is_some() && stock_namespace_probe.is_none() && stock_handoff_probe.is_none() && stock_map_probe.is_none() && stock_foot_probe.is_none())) && stock_session.is_none() {
        return Err("stock oracle flags require --stock-session".into());
    }
    if stock_session.is_some() && (csv.is_some() || oracle_interval == Some(0)) {
        return Err("stock oracle requires positive interval; use a separate timing run for --csv".into());
    }
    Ok(Args {
        load: LoadConfig {
            retail_dir: retail.ok_or("set --ra2-dir or RA2_DIR")?,
            map: map.ok_or("--map is required")?,
            computers, seed, difficulty, passive_local, fixed_ffa: false, region_flights, region_anims, region_events, region_receivers, region_damage, region_volley, region_actors, region_active, region_joint_crossings, region_joint_claims, region_occupancy, region_claims, region_buildings, region_planning, region_post, region_fused,
        },
        run: RunConfig { tick_ms, max_frames: Some(ticks), paced },
        workers,
        csv, stock_session, stock_namespace_probe, stock_handoff_probe, stock_map_probe, stock_foot_probe, foot_probe, map_probe, oracle_interval: oracle_interval.unwrap_or(15), stock_mode: stock_mode.unwrap_or(1), stock_probe_stop, stock_roundtrip_at,
    })
}

fn write_csv(path: &Path, samples: &[FrameSample]) -> std::io::Result<()> {
    let mut out = BufWriter::new(std::fs::File::create(path)?);
    writeln!(out, "tick,ms,host_ms,world_tick,objects")?;
    for sample in samples {
        writeln!(out, "{},{:.3},{:.3},{},{}", sample.frame,
            sample.sim_work.as_secs_f64() * 1000.0,
            sample.host_work.as_secs_f64() * 1000.0,
            sample.world_tick, sample.objects)?;
    }
    out.flush()
}

fn run(args: Args) -> Result<(), String> {
    // The existing process-wide pool, not an additional pool per region.
    vera20k_core::sim::parallel::worker_pool()
        .num_threads(args.workers)
        .build_global()
        .map_err(|e| format!("configure worker pool: {e}"))?;
    if let Some(dir) = &args.stock_foot_probe {
        return vera20k_authority::native_foot_probe::run(&args.load, dir, args.stock_mode,
            args.run.max_frames.ok_or("Foot probe requires finite frame count")?.get(),
            args.run.tick_ms.get(), args.foot_probe.clone());
    }
    if let Some(dir) = &args.stock_map_probe {
        return vera20k_authority::native_map_probe::run(&args.load,dir,args.stock_mode,
            args.run.max_frames.ok_or("map probe needs finite frame count")?.get(),args.run.tick_ms.get(),args.map_probe);
    }
    if let Some(dir) = &args.stock_handoff_probe {
        return vera20k_authority::handoff_probe::run(&args.load,dir,args.stock_mode);
    }
    if let Some(dir) = &args.stock_namespace_probe {
        return vera20k_authority::namespace_probe::run(&args.load,dir,args.stock_mode,
            args.run.max_frames.ok_or("namespace probe needs finite frame count")?.get(),args.run.tick_ms.get());
    }
    if let Some(dir) = &args.stock_session {
        use vera20k_authority::session::{SessionAuthority, StockSession};
        use vera20k_core::sim::command::Command;
        if dir.exists() { return Err("stock oracle output directory already exists".into()); }
        let (mut session, client) = StockSession::load_mode(&args.load, args.run, args.stock_mode, Some(args.oracle_interval))?;
        if let Some(frame) = args.stock_roundtrip_at { session.set_residency_audit(frame)?; }
        let probe_actor = if args.stock_probe_stop {
            let entity_id = session.probe_actor().ok_or("stock probe needs a local mobile actor")?;
            let ticket = client.admit(1, Command::Stop { entity_id })?;
            println!("stock_probe actor={entity_id} sequence={} frame={}", ticket.sequence, ticket.frame);
            Some(entity_id)
        } else { None };
        let (report, trace) = session.run()?;
        let receipts = client.take_receipts()?;
        trace.ok_or("stock oracle missing")?.write(dir, args.workers, probe_actor, &receipts)
            .map_err(|e| format!("write stock oracle: {e}"))?;
        println!("stock_session_end committed={} native_hash={:016x} reason={:?} receipts={}",
            report.final_projection.committed_frames, report.final_hash, report.reason, receipts.len());
        return Ok(());
    }
    let runtime = load_skirmish(&args.load)?;
    println!("authority_start houses={} objects={}",
        runtime.simulation.houses().order().len(), runtime.simulation.entities().len());
    let (host, client) = AuthorityHost::new(runtime)?;
    println!(
        "authority_ready map={:?} requested_computers={} workers={} tick_ms={} paced={} region_flights={} region_anims={} region_events={} region_receivers={} region_damage={} region_volley={} region_actors={} region_active={} region_joint_crossings={} region_joint_claims={} region_occupancy={} region_claims={} region_buildings={} region_planning={} region_post={} region_fused={}",
        args.load.map, args.load.computers, args.workers, args.run.tick_ms, args.run.paced, args.load.region_flights, args.load.region_anims, args.load.region_events, args.load.region_receivers, args.load.region_damage, args.load.region_volley, args.load.region_actors, args.load.region_active, args.load.region_joint_crossings, args.load.region_joint_claims, args.load.region_occupancy, args.load.region_claims, args.load.region_buildings, args.load.region_planning, args.load.region_post, args.load.region_fused
    );
    // Intentionally keep a silent local client alive during the run. The
    // authority must progress without any request, poll or ACK from this client.
    let report = if let Some(path) = &args.csv {
        let (report, samples) = host.run_sampled(args.run)?;
        write_csv(path, &samples).map_err(|e| format!("{}: {e}", path.display()))?;
        report
    } else {
        host.run(args.run)?
    };
    drop(client);
    let view = report.final_projection;
    let mean = if view.committed_frames == 0 { 0.0 }
        else { report.total_work.as_secs_f64() * 1000.0 / view.committed_frames as f64 };
    println!(
        "authority_finished reason={:?} committed_frames={} tick={} objects={} \
         queued={} rejected={} projection_skips={} mean_work_ms={mean:.3} max_work_ms={:.3} hash={:016x}",
        report.reason, view.committed_frames, view.tick, view.objects,
        view.queued_commands, view.rejected_commands, report.projection_skips,
        report.max_frame_work.as_secs_f64() * 1000.0, report.final_hash,
    );
    let stats = report.region_stats;
    println!(
        "authority_region_flights batches={} region_jobs={} max_regions={} pure_commits={} crossings={} duplicate_fallbacks={}",
        stats.batches, stats.region_jobs, stats.max_regions, stats.pure_commits,
        stats.crossings, stats.duplicate_fallbacks
    );
    let events = stats.events;
    println!(
        "authority_region_events batches={} messages={} same_center={} cross_center={} multi_center={} expires={} deferred={} mailboxes={} peak_depth={} dense_batches={} heap_batches={} removed={} reuse_attempts={} replan_attempts={} deferred_attempts={}",
        events.batches, events.messages, events.same_center, events.cross_center, events.multi_center,
        events.expires, events.deferred, events.mailboxes, events.peak_depth, events.dense_batches, events.heap_batches, events.removed,
        events.reuse_attempts, events.replan_attempts, events.deferred_attempts,
    );
    let anims = report.region_anim_stats;
    println!("authority_region_anims batches={} worker_batches={} requests={} jobs={} max_regions={} updates={} noops={} deferred={} missing={} small_fallbacks={} duplicate_fallbacks={} local_fallbacks={}",
        anims.batches, anims.worker_batches, anims.requests, anims.jobs, anims.max_regions,
        anims.updates, anims.noops, anims.deferred, anims.missing, anims.small_fallbacks,
        anims.duplicate_fallbacks, anims.local_fallbacks);
    let stats = report.actor_region_stats;
    let volley = stats.volley;
    println!("authority_region_volley batches={} candidates={} recipes={} divide_keys={} jobs={} worker_batches={} queries={} hits={} divides_reused={} kernel_reused={}",
        volley.batches, volley.candidates, volley.recipes, volley.divide_keys, volley.jobs,
        volley.worker_batches, volley.queries, volley.hits, volley.divides_reused, volley.kernel_reused);
    let damage = stats.damage;
    println!("authority_region_damage batches={} regions={} jobs={} prepared={} attempted={} divides_reused={} kernel_reused={}",
        damage.batches, damage.regions, damage.jobs, damage.prepared, damage.attempted,
        damage.divides_reused, damage.kernel_reused);
    let receivers = stats.receivers;
    println!(
        "authority_region_receivers batches={} queued={} dispatched={} skipped={} entities={} terrain={} unknown={} repeated={} region_visits={} multi_region_batches={} max_regions={} max_records={}",
        receivers.batches, receivers.queued, receivers.dispatched, receivers.skipped,
        receivers.entities, receivers.terrain, receivers.unknown, receivers.repeated,
        receivers.region_visits, receivers.multi_region_batches, receivers.max_regions, receivers.max_records,
    );
    println!(
        "authority_region_actors mission_regions={} mission_rows={} migrations={} sleep_batches={} sleep_jobs={} sleep_visits={} ground_batches={} ground_jobs={} ground_steps={}",
        stats.active_mission_regions, stats.mission_rows, stats.mission_migrations,
        stats.sleep_batches, stats.sleep_jobs, stats.sleep_visits,
        stats.ground_batches, stats.ground_jobs, stats.ground_steps
    );
    println!(
        "authority_region_buildings renewals={} dispatches={} rate_dispatches={} rate_worker_dispatches={} worker_batches={}",
        stats.building_renewals, stats.building_dispatches, stats.building_rate_dispatches, stats.building_rate_worker_dispatches, stats.building_worker_batches,
    );
    let active = stats.active_pose;
    println!("authority_region_active batches={} worker_batches={} rows={} jobs={} regions={} slot_domain={}",
        active.batches, active.worker_batches, active.rows, active.jobs, active.regions, active.slot_domain);
    let planning = stats.planning;
    println!(
        "authority_region_planning batches={} regions={} jobs={} actors={} scans={} building_scans={}",
        planning.batches, planning.regions, planning.jobs, planning.actors, planning.scans, planning.building_scans,
    );
    let post = stats.post;
    println!(
        "authority_region_post batches={} worker_batches={} jobs={} infantry={} facing={}",
        post.batches, post.worker_batches, post.jobs, post.infantry, post.facing,
    );
    let fused = post.fused;
    println!(
        "authority_region_fused batches={} worker_batches={} full_batches={} full_worker_batches={} body_frames={} countdowns={} turret_frames={} lift_clears={} mixed_rows={} regions={} jobs={} largest_job={} sound_barriers={} jumpjet_barriers={} admission_fallbacks={}",
        fused.batches, fused.worker_batches, fused.full_batches, fused.full_worker_batches,
        fused.body_frames, fused.countdowns, fused.turret_frames, fused.lift_clears, fused.mixed_rows, fused.regions, fused.jobs, fused.largest_job,
        fused.sound_barriers, fused.jumpjet_barriers, fused.admission_fallbacks,
    );
    let stats = report.occupancy_region_stats;
    println!(
        "authority_region_occupancy regions={} cells={} batches={} worker_batches={} jobs={} crossings={} serial_crossings={} boundary_crossings={}",
        stats.regions, stats.cells, stats.batches, stats.worker_batches, stats.jobs, stats.crossings, stats.serial_crossings, stats.boundary_crossings
    );
    println!("authority_region_joint_crossings batches={} worker_batches={} rows={} jobs={}",
        stats.joint_batches, stats.joint_worker_batches, stats.joint_rows, stats.joint_jobs);
    let stats = report.claim_region_stats;
    println!(
        "authority_region_claims regions={} cells={} batches={} worker_batches={} jobs={} largest_job={} requests={} accepted={} rejected={} boundary_requests={} serial_candidates={} single_component_runs={}",
        stats.regions, stats.cells, stats.batches, stats.worker_batches, stats.jobs, stats.largest_job,
        stats.requests, stats.accepted, stats.rejected, stats.boundary_requests, stats.serial_candidates, stats.single_component_runs
    );
    println!("authority_region_joint_claims batches={} jobs={} requests={} accepted={}",
        stats.joint_batches, stats.joint_jobs, stats.joint_requests, stats.joint_accepted);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match parse(args.into_iter()).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vera20k-server: {error}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_session_is_opt_in_and_uses_original_hard() {
        let args = parse(["--ra2-dir", "retail", "--map", "small.map", "--stock-session", "oracle"]
            .into_iter().map(str::to_owned)).unwrap();
        assert!(matches!(args.load.difficulty, Difficulty::Hard));
        assert!(!args.load.fixed_ffa);
        assert_eq!(args.stock_mode, 1);
        assert_eq!(args.oracle_interval, 15);
        let ffa = parse(["--ra2-dir", "retail", "--map", "small.map", "--stock-session", "oracle", "--stock-mode", "2"]
            .into_iter().map(str::to_owned)).unwrap();
        assert_eq!(ffa.stock_mode, 2);
        assert!(!ffa.load.fixed_ffa);
        assert!(parse(["--ra2-dir", "retail", "--map", "small.map", "--oracle-interval", "15"]
            .into_iter().map(str::to_owned)).is_err());
        assert!(parse(["--ra2-dir", "retail", "--map", "small.map", "--stock-session", "oracle", "--csv", "frames.csv"]
            .into_iter().map(str::to_owned)).is_err());
    }

    #[test]
    fn namespace_probe_is_separate_and_bounded() {
        let base=["--ra2-dir","retail","--map","small.map","--stock-namespace-probe","ns","--ticks","30"];
        let args=parse(base.into_iter().map(str::to_owned)).unwrap();
        assert_eq!(args.stock_namespace_probe.as_deref(),Some(Path::new("ns")));
        assert!(args.stock_session.is_none());
        assert!(matches!(args.load.difficulty,Difficulty::Hard));
        for extra in [["--csv","x.csv"],["--stock-session","oracle"],["--oracle-interval","1"],["--ticks","901"]] {
            assert!(parse(base.into_iter().chain(extra).map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn handoff_probe_is_boot_only_and_separate() {
        let base=["--ra2-dir","retail","--map","small.map","--stock-handoff-probe","handoff","--ticks","1"];
        let args=parse(base.into_iter().map(str::to_owned)).unwrap();
        assert_eq!(args.stock_handoff_probe.as_deref(),Some(Path::new("handoff")));
        assert!(matches!(args.load.difficulty,Difficulty::Hard));
        for extra in [["--csv","x.csv"],["--stock-session","oracle"],["--stock-namespace-probe","ns"],["--ticks","2"]] {
            assert!(parse(base.into_iter().chain(extra).map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn native_map_probe_requires_bounded_separate_run() {
        let base=["--ra2-dir","retail","--map","small.map","--stock-map-probe","map-proof",
            "--ticks","60","--map-probe-cols","3","--map-probe-rows","2","--map-probe-halo","1","--map-probe-interval","15"];
        let args=parse(base.into_iter().map(str::to_owned)).unwrap();
        assert_eq!(args.stock_map_probe.as_deref(),Some(Path::new("map-proof")));
        assert_eq!((args.map_probe.cols,args.map_probe.rows,args.map_probe.halo,args.map_probe.interval),(3,2,1,15));
        assert!(matches!(args.load.difficulty,Difficulty::Hard));
        for extra in [["--ticks","901"],["--map-probe-cols","0"],["--map-probe-halo","33"],["--map-probe-interval","0"],
            ["--csv","x.csv"],["--stock-session","oracle"],["--stock-handoff-probe","handoff"]]{
            assert!(parse(base.into_iter().chain(extra).map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn native_foot_probe_requires_every_frame_and_coverage_options() {
        let base=["--ra2-dir","retail","--map","small.map","--stock-foot-probe","foot-proof","--ticks","60"];
        let args=parse(base.into_iter().map(str::to_owned)).unwrap();
        assert_eq!(args.stock_foot_probe.as_deref(),Some(Path::new("foot-proof")));
        assert_eq!((args.foot_probe.auto_orders,args.foot_probe.min_crossings,args.foot_probe.min_command_crossings),(4,1,1));
        assert!(matches!(args.load.difficulty,Difficulty::Hard));
        for extra in [["--ticks","901"],["--map-probe-interval","2"],["--foot-probe-auto-orders","129"],
            ["--stock-map-probe","map-proof"],["--stock-handoff-probe","handoff"],["--csv","x.csv"]] {
            assert!(parse(base.into_iter().chain(extra).map(str::to_owned)).is_err());
        }
        let explicit=parse(base.into_iter().chain(["--foot-probe-orders","orders.csv"]).map(str::to_owned)).unwrap();
        assert_eq!(explicit.foot_probe.auto_orders,0);
        assert!(parse(base.into_iter().chain(["--foot-probe-orders","orders.csv","--foot-probe-auto-orders","4"]).map(str::to_owned)).is_err());
    }

    #[test]
    fn regional_animation_clocks_are_opt_in() {
        let args = parse(["--ra2-dir", "retail", "--map", "small.map"]
            .into_iter().map(str::to_owned)).unwrap();
        assert!(args.csv.is_none());
        assert!(!args.load.region_anims);
        assert!(!args.load.region_active);
        assert!(!args.load.region_joint_crossings);
        assert!(!args.load.region_joint_claims);
    }

    #[test]
    fn parses_large_skirmish_with_explicit_limits() {
        let args = parse([
            "--ra2-dir", "retail", "--map", "large.map", "--computers", "119",
            "--seed", "0x1234", "--workers", "6", "--ticks", "30", "--csv", "frames.csv", "--paced", "--region-flights", "--region-anims", "--region-events", "--region-receivers", "--region-damage", "--region-volley", "--region-actors", "--region-active", "--region-joint-crossings", "--region-joint-claims", "--region-occupancy", "--region-claims", "--region-buildings", "--region-planning", "--region-post", "--region-fused",
        ].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(args.load.computers, 119);
        assert_eq!(args.load.seed, 0x1234);
        assert_eq!(args.run.max_frames.unwrap().get(), 30);
        assert!(args.run.paced);
        assert_eq!(args.csv.as_deref(), Some(Path::new("frames.csv")));
        assert!(args.load.region_flights);
        assert!(args.load.region_anims);
        assert!(args.load.region_events);
        assert!(args.load.region_receivers);
        assert!(args.load.region_damage);
        assert!(args.load.region_volley);
        assert!(args.load.region_actors);
        assert!(args.load.region_active);
        assert!(args.load.region_joint_crossings);
        assert!(args.load.region_joint_claims);
        assert!(args.load.region_occupancy);
        assert!(args.load.region_claims);
        assert!(args.load.region_buildings);
        assert!(args.load.region_planning);
        assert!(args.load.region_post);
        assert!(args.load.region_fused);
    }
}
