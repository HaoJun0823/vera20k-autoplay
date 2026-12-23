// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Replaceable native game child. No external sockets or independent game rules.

use anyhow::{Result, anyhow, ensure};
use serde_json::{json, to_value};
use std::io::{self, BufReader};
use std::path::Path;
use vera20k_play_cli::play_cli::{Event, Request, Session, SessionOptions};
use vera20k_skirmish_launch::skirmish_launch::{AiDifficulty, LaunchCountry};
use crate::protocol::{Manifest, Reply, Work, MAX_REQUEST, read_line, write_reply, NativeMeta};

pub fn start_session(manifest: &Manifest) -> Result<(Session, Event)> {
    manifest.validate()?;
    let launch = manifest.launch.clone();
    let countries = [
        LaunchCountry::Russia, LaunchCountry::Cuba, LaunchCountry::Libya,
        LaunchCountry::France, LaunchCountry::Germany, LaunchCountry::Korea,
        LaunchCountry::Iraq,
    ];
    let options = SessionOptions {
        retail_dir: launch.retail_dir,
        map: launch.map,
        seed: launch.seed,
        opponents: countries[..launch.opponents].iter()
            .map(|&country| (country, AiDifficulty::Easy)).collect(),
        max_ticks: launch.max_ticks,
        spectate: launch.spectate,
        bots: Vec::new(),
    };
    match launch.configured {
        Some(config) => Session::start_configured(options, config),
        None => Session::start(options),
    }.map_err(|error| anyhow!(error))
}

fn observer_picture(session:&Session,manifest:&Manifest)->Result<serde_json::Value> {
    // The native client never reads the D3 projection; avoid duplicating the
    // full scene on each authority tick. Other observer/dev modes retain it.
    if manifest.launch.native_client {
        return Ok(json!({"tick":session.native_frontier_tick()}));
    }
    Ok(to_value(if manifest.launch.local_demo {session.local_demo_frame()} else {session.observer_frame()})?)
}

fn publish_reply(
    output:&mut impl io::Write,session:&Session,manifest:&Manifest,mut reply:Reply,
)->Result<()> {
    if manifest.launch.native_client && reply.observer.is_some()
        && matches!(reply.event["event"].as_str(),Some("ready"|"state"|"finished")) {
        // A transient failed presentation capture must not mutate or stop
        // authority. Recovery and the durable journal are unchanged.
        match session.capture_server_checkpoint() {
            Ok(bytes) if !bytes.is_empty()
                && bytes.len()<=vera20k_util::util::watch_local::MAX_NATIVE_FRAME => {
                reply.native_meta=Some(NativeMeta{length:bytes.len(),
                    sha256:vera20k_util::util::sha256::sha256_hex(&bytes)});
                reply.native_bytes=Some(std::sync::Arc::new(bytes));
            }
            Ok(_) => eprintln!("native presentation frame exceeds size limit"),
            Err(error) => eprintln!("native presentation capture refused: {error}"),
        }
    }
    write_reply(output,&reply)
}

pub fn run(manifest_path: &Path) -> Result<()> {
    let manifest: Manifest = serde_json::from_reader(std::fs::File::open(manifest_path)?)?;
    let (mut session, ready) = start_session(&manifest)?;
    let dir = manifest_path.parent().ok_or_else(|| anyhow!("missing manifest directory"))?;
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = io::stdout().lock();
    publish_reply(&mut output, &session, &manifest, Reply {
        id: 0, event: to_value(ready)?, observer: Some(observer_picture(&session,&manifest)?), rng_sha256: None, native_meta:None,native_bytes:None,
    })?;
    let mut last_id = 0u64;
    let mut ended = false;
    while let Some(bytes) = read_line(&mut input, MAX_REQUEST)? {
        let work: Work = serde_json::from_slice(&bytes)?;
        ensure!(last_id.checked_add(1) == Some(work.id), "stale or skipped IPC operation");
        last_id = work.id;
        ensure!(!ended, "cannot change a finished native match");
        if work.request["cmd"] == "restore_checkpoint" {
            // A private trial must be the very first operation in a freshly
            // initialized worker. If it fails the entire child is discarded.
            ensure!(last_id == 1, "checkpoint restoration must precede other operations");
            let reference: crate::journal::CheckpointRef = serde_json::from_value(work.request["reference"].clone())?;
            let result = crate::checkpoint::restore_in_worker(&mut session, manifest_path, &manifest, &reference);
            let reply = match result {
                Ok(()) => Reply { id: last_id, event: to_value(session.handle(Request::State))?,
                    observer: Some(observer_picture(&session,&manifest)?), rng_sha256: Some(crate::checkpoint::rng_hash(&session)),native_meta:None,native_bytes:None },
                Err(error) => Reply { id: last_id, event: json!({"event":"error","message":format!("{error:#}"),"fatal":true}),
                    observer: None, rng_sha256: None,native_meta:None,native_bytes:None },
            };
            let failed = reply.event["event"] == "error";
            publish_reply(&mut output,&session,&manifest,reply)?;
            if failed { break; }
            continue;
        }
        if work.request["cmd"] == "checkpoint" {
            let result = work.request["file"].as_str().ok_or_else(|| anyhow!("missing checkpoint basename"))
                .and_then(|name| crate::checkpoint::capture(&mut session, dir, name));
            let event = match result {
                Ok(candidate) => json!({"event":"checkpoint_candidate","candidate":candidate}),
                Err(error) => {
                    let message = format!("{error:#}");
                    let fatal = message.contains("checkpoint capture mutated native state");
                    json!({"event":"error","message":message,"fatal":fatal})
                }
            };
            let failed = event["fatal"].as_bool() == Some(true);
            publish_reply(&mut output, &session, &manifest, Reply { id: last_id, event, observer: None, rng_sha256: None,native_meta:None,native_bytes:None })?;
            if failed { break; }
            continue;
        }
        let request: Request = serde_json::from_value(work.request)?;
        ensure!(matches!(&request, Request::Tick { .. } | Request::Order { .. }), "unsupported worker operation");
        let event = session.handle(request);
        let snapshot = matches!(&event, Event::State { .. } | Event::Finished { .. });
        let fatal = matches!(&event, Event::Error { fatal: true, .. });
        ended = matches!(&event, Event::Finished { .. });
        publish_reply(&mut output, &session, &manifest, Reply {
            id: last_id, event: to_value(event)?,
            observer: if snapshot { Some(observer_picture(&session,&manifest)?) } else { None },
            rng_sha256: if work.rng_receipt && !fatal { Some(crate::checkpoint::rng_hash(&session)) } else { None },
            native_meta:None,native_bytes:None,
        })?;
        if fatal {
            break;
        }
    }
    Ok(())
}
