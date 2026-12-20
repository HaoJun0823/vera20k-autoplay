// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

use std::io::{BufWriter, Write};
use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;
use std::process::ExitCode;

use vera20k_authority::federation::{self, Mode};
use vera20k_authority::{Difficulty, LoadConfig, RunConfig, StopReason};
use vera20k_core::headless_scenario::SIM_TICK_MS;

const USAGE: &str = "vera20k-federation --map PATH [--map PATH ...] --ra2-dir DIR --out NEW_DIR
    [--instances N] [--computers N] [--workers N] [--ticks N]
    [--seed N] [--difficulty mixed|easy|normal|hard|vera] [--mode serial|parallel]
One map can be replicated into N fully independent skirmishes, or specify N maps.
All experimental region switches are off; every region has one passive local seat.
Defaults: 4 instances (one map), 29 computers/instance, 4 shared workers,
3000 committed frames, seed 24301 + region ID, hard, parallel.
Output directory must not exist. No client, global-game or boundary migration yet.";

fn run() -> Result<(), String> {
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
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            println!("{USAGE}");
            return Ok(());
        }
        let value = args.next().ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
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
            "--mode" => mode = match value.as_str() {
                "serial" => Mode::Serial,
                "parallel" => Mode::Parallel,
                _ => return Err("invalid mode".into()),
            },
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    let n = instances.unwrap_or(if maps.len() <= 1 { 4 } else { maps.len() });
    if !(1..=32).contains(&n) || !(1..=119).contains(&computers)
        || !(1..=128).contains(&workers) || ticks.get() > 1_000_000
        || maps.is_empty() || (maps.len() != 1 && maps.len() != n)
        || seed.checked_add((n - 1) as u32).is_none()
    {
        return Err("invalid map count, instances, computers, workers, ticks or seed".into());
    }
    if maps.len() == 1 {
        maps.resize(n, maps[0].clone());
    }
    let retail = retail.ok_or("set --ra2-dir or RA2_DIR")?;
    let output = output.ok_or("--out is required")?;
    std::fs::create_dir(&output).map_err(|e| format!("create {}: {e}", output.display()))?;
    vera20k_core::sim::parallel::worker_pool().num_threads(workers).build_global()
        .map_err(|e| format!("configure shared worker pool: {e}"))?;
    let loads = maps.into_iter().enumerate().map(|(region, map)| LoadConfig {
        retail_dir: retail.clone(), map, seed: seed + region as u32, computers, difficulty,
        passive_local: true,
        region_flights: false, region_anims: false, region_events: false,
        region_receivers: false, region_damage: false, region_volley: false,
        region_actors: false, region_active: false, region_joint_crossings: false,
        region_joint_claims: false, region_buildings: false, region_planning: false,
        region_post: false, region_fused: false, region_occupancy: false, region_claims: false,
    }).collect();
    let config = RunConfig {
        tick_ms: NonZeroU32::new(SIM_TICK_MS).ok_or("invalid native tick")?,
        max_frames: Some(ticks), paced: false,
    };
    println!("federation_start mode={mode:?} instances={n} computers_per_instance={computers} shared_workers={workers} ticks={ticks} seed={seed} difficulty={difficulty:?}");
    let report = federation::run(loads, config, mode)?;
    let elapsed = report.elapsed.as_secs_f64() * 1000.0;
    let total: u64 = report.regions.iter().map(|r| r.report.final_projection.committed_frames).sum();
    let all_completed = report.regions.iter().all(|r| {
        r.report.reason == StopReason::Limit
            && r.report.final_projection.committed_frames == ticks.get()
            && r.samples.len() as u64 == ticks.get()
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
        }
        summary.flush()?;
        // Write the manifest last: a missing manifest denotes an incomplete run.
        let mut manifest = BufWriter::new(std::fs::File::create(output.join("run.csv"))?);
        writeln!(manifest, "mode,instances,shared_workers,seats,computers,ticks,elapsed_ms,total_frames,all_completed")?;
        writeln!(manifest, "{mode:?},{n},{workers},{},{},{ticks},{elapsed:.3},{total},{all_completed}",
            report.seats.len(), n * computers)?;
        manifest.flush()
    };
    write().map_err(|e| format!("write benchmark output: {e}"))?;
    println!("federation_finished elapsed_ms={elapsed:.3} region_frames={total} all_completed={all_completed}");
    if !all_completed {
        return Err("at least one region ended before the requested frame limit; inspect CSV".into());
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
