// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Experimental, local checkpoint capture and offline same-build admission.
//! A receipt is committed only after the binary is synced and checked against
//! the confirmed journal frontier. DS-B2 may trial a committed candidate
//! only with a recorded, nonempty native/RNG-witnessed suffix.

use anyhow::{Context, Result, ensure, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, to_value};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use vera20k_play_cli::play_cli::{Request, Session};
use crate::journal::{CheckpointRef, Journal, executable_hash};
use crate::protocol::{Manifest, Signature, valid_digest};

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_RECEIPT: u64 = 64 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub rng_sha256: String,
    pub signature: Signature,
    pub capture_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    version: u32,
    instance: u64,
    generation: u64,
    executable_sha256: String,
    manifest_sha256: String,
    prefix_steps: usize,
    candidate: Candidate,
}

fn sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    use std::fmt::Write as _;
    let mut s = String::with_capacity(64);
    for byte in digest.iter() {
        // Writing to an owned string is infallible.
        let _ = write!(s, "{byte:02x}");
    }
    s
}

fn ms(start: Instant) -> u64 { start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64 }

pub fn valid_receipt_name(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|stem| file_path(Path::new("."), &format!("{stem}.bin")).is_ok())
}

fn file_path(dir: &Path, name: &str) -> Result<PathBuf> {
    ensure!(name.starts_with("checkpoint-") && name.ends_with(".bin") && name.len() <= 128
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'),
        "invalid private checkpoint basename");
    Ok(dir.join(name))
}

fn receipt_path(binary: &Path) -> PathBuf { binary.with_extension("json") }

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    ensure!(file.metadata()?.is_file() && file.metadata()?.len() <= limit, "checkpoint file size limit");
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "checkpoint file grew over limit");
    Ok(bytes)
}

fn native_state(session: &mut Session) -> Result<Signature> {
    Signature::of(&to_value(session.handle(Request::State))?)?.context("missing checkpoint state")
}

pub fn rng_hash(session: &Session) -> String { sha256(&session.checkpoint_rng_receipt()) }

pub fn capture(session: &mut Session, dir: &Path, name: &str) -> Result<Candidate> {
    let path = file_path(dir, name)?;
    let start = Instant::now();
    let signature = native_state(session)?;
    ensure!(matches!(signature, Signature::State { .. }), "checkpoint capture requires a live native state");
    let rng_sha256 = rng_hash(session);
    let bytes = session.capture_server_checkpoint().map_err(|e| anyhow!(e))?;
    ensure!(!bytes.is_empty() && bytes.len() as u64 <= MAX_BYTES, "checkpoint too large");
    // A crash during this exclusive write can leave an orphan binary, but
    // never a committed receipt. It is retained for investigation.
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    ensure!(native_state(session)? == signature && rng_hash(session) == rng_sha256,
        "checkpoint capture mutated native state");
    Ok(Candidate {
        file: name.into(), bytes: bytes.len() as u64, sha256: sha256(&bytes),
        rng_sha256, signature, capture_ms: ms(start),
    })
}

fn expected_prefix(journal: &Journal, steps: usize) -> Result<&Signature> {
    ensure!(steps > 0 && steps <= journal.steps.len(), "checkpoint requires a confirmed noninitial batch");
    let signature = &journal.steps[steps - 1].signature;
    ensure!(matches!(signature, Signature::State { .. }), "checkpoint requires a confirmed live tick batch (no uncommitted order)");
    Ok(signature)
}

pub fn admit(journal: &Journal, expected_name: &str, candidate: Candidate) -> Result<(CheckpointRef, Value)> {
    ensure!(!journal.ended(), "checkpoint frontier is terminal");
    ensure!(candidate.file == expected_name && &candidate.signature == expected_prefix(journal, journal.steps.len())?,
        "checkpoint identity or frontier mismatch");
    ensure!(candidate.bytes > 0 && candidate.bytes <= MAX_BYTES
        && valid_digest(&candidate.sha256) && valid_digest(&candidate.rng_sha256), "invalid checkpoint size/digest");
    if let Some(expected_rng) = journal.steps.last().and_then(|s| s.rng_sha256.as_ref()) {
        ensure!(expected_rng == &candidate.rng_sha256, "capture differs from confirmed RNG frontier");
    }
    let dir = journal.manifest_path.parent().context("manifest directory")?;
    let path = file_path(dir, expected_name)?;
    ensure!(fs::metadata(&path)?.len() == candidate.bytes && executable_hash(&path)? == candidate.sha256,
        "checkpoint size/digest mismatch");
    let receipt = Receipt {
        version: 1, instance: journal.manifest.instance, generation: journal.generation,
        executable_sha256: journal.manifest.executable_sha256.clone(),
        manifest_sha256: executable_hash(&journal.manifest_path)?,
        prefix_steps: journal.steps.len(), candidate,
    };
    let path = receipt_path(&path);
    // Publish the receipt last. A partial receipt is rejected by offline
    // admission; no checkpoint is used merely because a binary exists.
    let mut out = OpenOptions::new().write(true).create_new(true).open(&path)?;
    serde_json::to_writer_pretty(&mut out, &receipt)?;
    out.sync_all()?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    let reference = CheckpointRef {
        receipt: path.file_name().and_then(|s| s.to_str()).context("receipt basename")?.into(),
        receipt_sha256: executable_hash(&path)?,
        prefix_steps: receipt.prefix_steps, tick: receipt.candidate.signature.tick(),
        generation: receipt.generation,
    };
    Ok((reference, json!({"event":"checkpoint_candidate_saved","receipt":path,
        "tick":receipt.candidate.signature.tick(),"prefix_steps":receipt.prefix_steps,
        "bytes":receipt.candidate.bytes,"capture_ms":receipt.candidate.capture_ms,
        "native_checkpoint":true,"recovery_eligible":false})))
}

#[derive(Debug, Clone)]
pub struct RecoveryPlan {
    pub reference: CheckpointRef,
    pub signature: Signature,
    pub rng_sha256: String,
}

fn referenced_receipt(manifest_path: &Path, manifest: &Manifest, reference: &CheckpointRef) -> Result<(PathBuf, Receipt)> {
    let dir = manifest_path.parent().context("manifest directory")?;
    ensure!(valid_receipt_name(&reference.receipt), "invalid checkpoint reference basename");
    let stem = reference.receipt.strip_suffix(".json").context("receipt suffix")?;
    let binary = file_path(dir, &format!("{stem}.bin"))?;
    let receipt_bytes = read_bounded(&receipt_path(&binary), MAX_RECEIPT)?;
    ensure!(sha256(&receipt_bytes) == reference.receipt_sha256, "checkpoint receipt digest mismatch");
    let receipt: Receipt = serde_json::from_slice(&receipt_bytes)?;
    let name = binary.file_name().and_then(|s| s.to_str()).context("checkpoint basename")?;
    ensure!(receipt.version == 1 && receipt.instance == manifest.instance
        && receipt.executable_sha256 == manifest.executable_sha256
        && receipt.manifest_sha256 == executable_hash(manifest_path)?
        && receipt.generation == reference.generation && receipt.prefix_steps == reference.prefix_steps
        && receipt.candidate.file == name && receipt.candidate.signature.tick() == reference.tick
        && valid_digest(&receipt.candidate.sha256) && valid_digest(&receipt.candidate.rng_sha256)
        && receipt.candidate.bytes > 0 && receipt.candidate.bytes <= MAX_BYTES,
        "checkpoint reference does not match receipt/manifest");
    Ok((binary, receipt))
}

/// No native worker or observer publication here. Require a real subsequent
/// committed tick and receipt on EVERY suffix step; otherwise choose full
/// replay. Most recent usable candidate first, never a pruned/rejected one.
pub fn choose(journal: &Journal) -> Option<RecoveryPlan> {
    for reference in journal.checkpoints.iter().rev() {
        if journal.rejected_checkpoints.contains(&reference.receipt)
            || reference.prefix_steps >= journal.steps.len() || reference.tick >= journal.frontier() {
            continue;
        }
        let Some(prefix) = journal.steps.get(reference.prefix_steps.checked_sub(1)?) else { continue; };
        let Some(expected_rng) = prefix.rng_sha256.as_ref() else { continue; };
        // Suffix is from the real committed journal, not another prediction.
        if journal.steps[reference.prefix_steps..].iter().any(|s| s.rng_sha256.is_none()) {
            continue;
        }
        match referenced_receipt(&journal.manifest_path, &journal.manifest, reference) {
            Ok((binary, receipt)) => {
                if !binary.is_file() { continue; } // normally pruned old binary
                if prefix.signature != receipt.candidate.signature || expected_rng != &receipt.candidate.rng_sha256 {
                    eprintln!("checkpoint {} differs from its journal frontier", reference.receipt);
                    continue;
                }
                return Some(RecoveryPlan { reference: reference.clone(),
                    signature: receipt.candidate.signature, rng_sha256: receipt.candidate.rng_sha256 });
            }
            Err(error) => eprintln!("checkpoint {} cannot be considered: {error:#}", reference.receipt),
        }
    }
    None
}

/// This runs only inside a fresh worker after it produced its original ready
/// signature. The supervisor separately checks the restored state and every
/// later operation before any observer picture may escape.
pub fn restore_in_worker(session: &mut Session, manifest_path: &Path, manifest: &Manifest,
    reference: &CheckpointRef) -> Result<()> {
    let (binary, receipt) = referenced_receipt(manifest_path, manifest, reference)?;
    let bytes = read_bounded(&binary, MAX_BYTES)?;
    ensure!(bytes.len() as u64 == receipt.candidate.bytes && sha256(&bytes) == receipt.candidate.sha256,
        "binary checkpoint digest mismatch");
    session.restore_server_checkpoint(&bytes).map_err(|e| anyhow!(e))?;
    ensure!(native_state(session)? == receipt.candidate.signature && rng_hash(session) == receipt.candidate.rng_sha256,
        "checkpoint restore state/RNG differs from committed receipt");
    Ok(())
}

/// The journal and JSON receipts are immutable evidence. Only rotate OLD
/// admitted binaries within this active match, never rejected candidates or
/// unfamiliar/orphan files. New receipt and journal are synced beforehand.
/// Missing/pruned binaries are never selected; complete replay remains.
pub fn prune_old_binaries(journal: &Journal, retain: usize) {
    let Some(dir) = journal.manifest_path.parent() else { return; };
    for reference in journal.checkpoints.iter().filter(|c| !journal.rejected_checkpoints.contains(&c.receipt))
        .rev().skip(retain) {
        // Avoid rereading all old receipts on every periodic capture.
        let Some(stem) = reference.receipt.strip_suffix(".json") else { continue; };
        let Ok(path) = file_path(dir, &format!("{stem}.bin")) else { continue; };
        if !path.is_file() { continue; }
        let Ok((binary, receipt)) = referenced_receipt(&journal.manifest_path, &journal.manifest, reference) else { continue; };
        if let Ok(meta) = fs::symlink_metadata(&binary) {
            // Preserve suspicious files rather than erasing evidence.
            if !meta.file_type().is_file() || meta.len() != receipt.candidate.bytes { continue; }
            if let Err(error) = fs::remove_file(&binary) {
                eprintln!("could not rotate old checkpoint {}: {error}", binary.display());
            }
        }
    }
}

/// Independent, cold-process proof. Does not write to the confirmed journal,
/// does not start a supervisor, and does not publish any observer stream.
pub fn verify(dir: &Path, receipt_name: &str) -> Result<Value> {
    let start = Instant::now();
    let hash = executable_hash(&std::env::current_exe()?)?;
    // Acquire the existing exclusive lock; the live host must be stopped.
    let journal = Journal::open(dir, &hash)?;
    let name = receipt_name.strip_suffix(".json").context("use the checkpoint receipt basename (.json)")?;
    let binary = file_path(dir, &format!("{name}.bin"))?;
    let receipt: Receipt = serde_json::from_slice(&read_bounded(&receipt_path(&binary), MAX_RECEIPT)?)?;
    let expected_name = binary.file_name().and_then(|s| s.to_str()).context("checkpoint basename")?;
    ensure!(receipt.version == 1 && receipt.instance == journal.manifest.instance
        && receipt.generation > 0 && receipt.generation <= journal.generation
        && receipt.executable_sha256 == hash && receipt.manifest_sha256 == executable_hash(&journal.manifest_path)?
        && receipt.candidate.file == expected_name, "checkpoint does not belong to this manifest/build");
    ensure!(&receipt.candidate.signature == expected_prefix(&journal, receipt.prefix_steps)?,
        "receipt differs from confirmed journal frontier");
    let bytes = read_bounded(&binary, MAX_BYTES)?;
    ensure!(bytes.len() as u64 == receipt.candidate.bytes && sha256(&bytes) == receipt.candidate.sha256,
        "binary checkpoint digest mismatch");
    let (mut session, ready) = crate::worker::start_session(&journal.manifest)?;
    let initial = Signature::of(&to_value(ready)?)?.context("missing initial state")?;
    ensure!(journal.initial.as_ref() == Some(&initial), "fresh map/rules/initial native identity mismatch");
    let load_start = Instant::now();
    session.restore_server_checkpoint(&bytes).map_err(|e| anyhow!(e))?;
    let load_ms = ms(load_start);
    ensure!(native_state(&mut session)? == receipt.candidate.signature && rng_hash(&session) == receipt.candidate.rng_sha256,
        "checkpoint admission state/RNG differs from live capture");
    let replay_start = Instant::now();
    let mut terminal = receipt.candidate.signature.clone();
    for (index, step) in journal.steps.iter().enumerate().skip(receipt.prefix_steps) {
        let request: Request = serde_json::from_value(step.request.clone())?;
        let event = session.handle(request);
        let signature = Signature::of(&to_value(event)?)?.context("checkpoint-tail operation rejected")?;
        ensure!(signature == step.signature, "checkpoint-tail divergence at step {index}: expected {:?}, actual {:?}",
            step.signature, signature);
        if let Some(expected) = &step.rng_sha256 {
            ensure!(&rng_hash(&session) == expected, "checkpoint-tail RNG divergence at step {index}");
        }
        terminal = signature;
    }
    let tail_steps = journal.steps.len() - receipt.prefix_steps;
    Ok(json!({"event":"checkpoint_verified","instance":receipt.instance,
        "checkpoint_tick":receipt.candidate.signature.tick(),"prefix_steps_skipped":receipt.prefix_steps,
        "tail_steps_verified":tail_steps,"tail_verified":tail_steps>0,
        "terminal_signature":terminal,"terminal_rng_sha256":rng_hash(&session),
        "bytes":receipt.candidate.bytes,"capture_ms":receipt.candidate.capture_ms,
        "load_ms":load_ms,"tail_replay_ms":ms(replay_start),"total_ms":ms(start),
        "recovery_eligible":false}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_nonlocal_basenames() {
        for name in ["../checkpoint-x.bin", "checkpoint-../x.bin", "checkpoint-x/bin.bin",
                    "checkpoint-x.json", "checkpoint-x\\x.bin", "/checkpoint-x.bin"] {
            assert!(file_path(Path::new("."), name).is_err(), "{name}");
        }
        assert!(file_path(Path::new("."), "checkpoint-1-2.bin").is_ok());
    }
}
