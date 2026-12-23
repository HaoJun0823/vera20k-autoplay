// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

mod checkpoint;
mod host;
mod journal;
mod protocol;
mod watch;
mod worker;

use anyhow::{Context, Result, bail, ensure};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use crate::protocol::{Launch, Manifest, VERSION};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "\
Usage: vera20k-dedicated-server --state-dir NEW_DIR --ra2-dir DIR
    [--map Dustbowl.mmx] [--seed 0] [--opponents 1] [--spectate]
    [--max-ticks N] [--batch-ticks 9] [--watch-target 127.0.0.1:32020]
    [--allow-lan-watch] [--health-timeout-seconds 120] [--max-restarts 3]
    [--reset-on-failure] [--checkpoint-recovery] [--checkpoint-every-ticks N]
    [--checkpoint-retain 4] [--journal-segment-steps 4096]
  or: vera20k-dedicated-server --resume EXISTING_DIR [watch and health options]

  or: vera20k-dedicated-server --verify-checkpoint EXISTING_DIR RECEIPT_BASENAME

Local admin stdin: JSON Lines (status, state, pause, resume, save, checkpoint, order,
kill_worker, reset with new state_dir, stop). EOF does not stop the instance.
The UDP feed is authorized-observer diagnostic state only, not player data.
Checkpoint recovery is opt-in; unproven candidates fall back to full replay.
Periodic checkpoints imply checkpoint recovery. Journal history is retained.
";

pub fn new_instance_id() -> Result<u64> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    Ok(((nanos as u64) ^ (u64::from(std::process::id()) << 32)).max(1))
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_some_and(|v| v == "--worker") {
        let _flag = args.next();
        let path = PathBuf::from(args.next().context("missing private worker manifest")?);
        ensure!(args.next().is_none(), "unexpected worker argument");
        return worker::run(&path);
    }
    if args.peek().is_some_and(|v| v == "--verify-checkpoint") {
        let _flag = args.next();
        let dir = PathBuf::from(args.next().context("missing checkpoint state directory")?);
        let receipt = args.next().context("missing checkpoint receipt basename")?;
        ensure!(args.next().is_none(), "unexpected checkpoint verification argument");
        println!("{}", checkpoint::verify(&dir, &receipt)?);
        return Ok(());
    }
    let mut directory = None;
    let mut resume = false;
    let mut retail_dir = None;
    let mut map = "Dustbowl.mmx".to_owned();
    let mut seed = 0;
    let mut opponents = None;
    let mut spectate = false;
    let mut max_ticks = None;
    let mut batch_ticks = 9;
    let mut target: SocketAddr = "127.0.0.1:32020".parse()?;
    let mut allow_lan = false;
    let mut health = 120;
    let mut max_restarts = 3;
    let mut reset_on_failure = false;
    let mut checkpoint_recovery = false;
    let mut checkpoint_every_ticks = 0u64;
    let mut checkpoint_retain = 4usize;
    let mut journal_segment_steps = journal::DEFAULT_SEGMENT_STEPS;
    let mut launch_option = false;

    while let Some(flag) = args.next() {
        let mut value = || args.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--help" | "-h" => { print!("{USAGE}"); return Ok(()); }
            "--state-dir" | "--resume" => {
                ensure!(directory.is_none(), "specify only one state directory");
                directory = Some(PathBuf::from(value()?));
                resume = flag == "--resume";
            }
            "--ra2-dir" => { retail_dir = Some(PathBuf::from(value()?)); launch_option = true; }
            "--map" => { map = value()?; launch_option = true; }
            "--seed" => { seed = value()?.parse()?; launch_option = true; }
            "--opponents" => { opponents = Some(value()?.parse()?); launch_option = true; }
            "--spectate" => { spectate = true; launch_option = true; }
            "--max-ticks" => { max_ticks = Some(value()?.parse()?); launch_option = true; }
            "--batch-ticks" => { batch_ticks = value()?.parse()?; launch_option = true; }
            "--watch-target" => target = value()?.parse()?,
            "--allow-lan-watch" => allow_lan = true,
            "--health-timeout-seconds" => health = value()?.parse()?,
            "--max-restarts" => max_restarts = value()?.parse()?,
            "--reset-on-failure" => reset_on_failure = true,
            "--checkpoint-recovery" => checkpoint_recovery = true,
            "--checkpoint-every-ticks" => checkpoint_every_ticks = value()?.parse()?,
            "--checkpoint-retain" => checkpoint_retain = value()?.parse()?,
            "--journal-segment-steps" => journal_segment_steps = value()?.parse()?,
            _ => bail!("unknown option {flag}; use --help"),
        }
    }
    ensure!((1..=3600).contains(&health) && max_restarts <= 10, "health timeout must be 1..=3600s; max restarts 0..=10");
    ensure!((2..=16).contains(&checkpoint_retain) && (4..=100_000).contains(&journal_segment_steps),
        "checkpoint retain must be 2..=16; journal segment steps 4..=100000");
    ensure!(checkpoint_every_ticks == 0 || (9..=1_000_000).contains(&checkpoint_every_ticks),
        "checkpoint interval must be 0 (disabled) or 9..=1000000 ticks");
    checkpoint_recovery |= checkpoint_every_ticks > 0;
    let dir = directory.context("--state-dir or --resume is required")?;
    let executable = std::env::current_exe()?;
    let hash = journal::executable_hash(&executable)?;
    // Validate destination before creating any on-disk match.
    let watch = watch::Watch::start(target, allow_lan)?;
    let journal = if resume {
        ensure!(!launch_option, "--resume uses the original launch manifest; no new launch options");
        journal::Journal::open(&dir, &hash)?
    } else {
        let retail_dir = std::fs::canonicalize(retail_dir.context("--ra2-dir is required for a new instance")?)?;
        // Use an absolute path for loose files; stock MIX names are preserved.
        let path = PathBuf::from(&map);
        if path.is_file() {
            map = std::fs::canonicalize(path)?.to_str().context("map path is not UTF-8")?.to_owned();
        }
        let manifest = Manifest { version: VERSION, instance: new_instance_id()?, executable_sha256: hash,
            launch: Launch { retail_dir, map, seed, opponents: opponents.unwrap_or(if spectate { 2 } else { 1 }),
                spectate, max_ticks, batch_ticks } };
        journal::Journal::create(&dir, manifest)?
    };
    host::Host::new(host::Options { executable, health_timeout: Duration::from_secs(health), max_restarts, reset_on_failure,
        checkpoint_recovery, checkpoint_every_ticks, checkpoint_retain, journal_segment_steps }, journal, watch)?.run()
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => { eprintln!("vera20k-dedicated-server: {error:#}"); ExitCode::FAILURE }
    }
}
