// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Confirmed append-only operations and checkpoint receipts. Rotation seals
//! the preceding segment; no confirmed history is truncated or overwritten.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use crate::protocol::{Manifest, Signature, MAX_REQUEST, read_line, validate_step, valid_digest};

const MAX_SEGMENT_BYTES: u64 = 64 * 1024 * 1024;
const ROTATE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_STEPS: usize = 1_000_000;
pub const DEFAULT_SEGMENT_STEPS: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub request: Value,
    pub signature: Signature,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rng_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointRef {
    pub receipt: String,
    pub receipt_sha256: String,
    pub prefix_steps: usize,
    pub tick: u64,
    pub generation: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case", deny_unknown_fields)]
enum Record {
    Start { signature: Signature },
    Step { step: Step },
    Pause { paused: bool },
    Generation { generation: u64 },
    Checkpoint { checkpoint: CheckpointRef },
    CheckpointRejected { receipt: String, reason: String },
    SegmentEnd { next: u32, steps: usize, tick: u64 },
}

pub struct Journal {
    pub manifest: Manifest,
    pub manifest_path: PathBuf,
    pub initial: Option<Signature>,
    pub steps: Vec<Step>,
    pub paused: bool,
    pub generation: u64,
    pub checkpoints: Vec<CheckpointRef>,
    pub rejected_checkpoints: BTreeSet<String>,
    // A dedicated lock file owns host exclusivity, so the confirmed journal
    // segments stay readable by local forensic observers on Windows too.
    _lock: File,
    file: File,
    bytes: u64,
    segment_bytes: u64,
    segment_steps: usize,
    segment_id: u32,
    sealed: bool,
    segment_limit: usize,
}

fn segment_name(id: u32) -> String {
    if id == 0 { "journal.jsonl".into() } else { format!("journal-{id:08}.jsonl") }
}

fn segment_ids(dir: &Path) -> Result<Vec<u32>> {
    let mut ids = vec![0];
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue; };
        let Some(number) = name.strip_prefix("journal-").and_then(|s| s.strip_suffix(".jsonl")) else { continue; };
        let id: u32 = number.parse().context("invalid journal segment name")?;
        ensure!(id != 0 && name == segment_name(id), "noncanonical journal segment name");
        ids.push(id);
    }
    ids.sort_unstable();
    ensure!(ids.iter().enumerate().all(|(i, id)| u32::try_from(i).ok() == Some(*id)),
        "journal segment gap or duplicate; preserve the match");
    Ok(ids)
}

impl Journal {
    fn empty(manifest: Manifest, manifest_path: PathBuf, lock: File, file: File) -> Result<Self> {
        Ok(Self {
            manifest, manifest_path, initial: None, steps: Vec::new(), paused: false,
            generation: 0, checkpoints: Vec::new(), rejected_checkpoints: BTreeSet::new(),
            _lock: lock, file, bytes: 0, segment_bytes: 0, segment_steps: 0,
            segment_id: 0, sealed: false, segment_limit: DEFAULT_SEGMENT_STEPS,
        })
    }

    pub fn create(dir: &Path, manifest: Manifest) -> Result<Self> {
        manifest.validate()?;
        fs::create_dir(dir).context("state directory must not exist; use --resume for existing instance")?;
        let manifest_path = dir.join("manifest.json");
        let mut out = OpenOptions::new().write(true).create_new(true).open(&manifest_path)?;
        serde_json::to_writer_pretty(&mut out, &manifest)?;
        out.sync_all()?;
        let lock = OpenOptions::new().read(true).write(true).create_new(true).open(dir.join("journal.lock"))?;
        lock.try_lock().map_err(std::io::Error::from).context("another host owns this journal")?;
        let file = OpenOptions::new().read(true).append(true).create_new(true).open(dir.join(segment_name(0)))?;
        file.sync_all()?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Self::empty(manifest, manifest_path, lock, file)
    }

    pub fn open(dir: &Path, executable_sha256: &str) -> Result<Self> {
        let manifest_path = dir.join("manifest.json");
        let manifest: Manifest = serde_json::from_reader(File::open(&manifest_path)?)?;
        manifest.validate()?;
        ensure!(manifest.executable_sha256 == executable_sha256, "recovery requires the same executable; preserve the old instance");
        let lock = OpenOptions::new().read(true).write(true).open(dir.join("journal.lock"))?;
        lock.try_lock().map_err(std::io::Error::from).context("another host owns this journal")?;
        let file = OpenOptions::new().read(true).append(true).open(dir.join(segment_name(0)))?;
        let mut journal = Self::empty(manifest, manifest_path, lock, file)?;
        let ids = segment_ids(dir)?;
        let last = *ids.last().context("missing journal")?;
        for id in ids {
            let file = if id == 0 { journal.file.try_clone()? } else {
                OpenOptions::new().read(true).append(true).open(dir.join(segment_name(id)))?
            };
            let len = file.metadata()?.len();
            if id != 0 && !journal.sealed {
                // Rotation creates/syncs the new empty file BEFORE sealing
                // the old. A crash in that window leaves a harmless orphan.
                // Keep old active; the next rotation may reuse only this
                // final, verified-empty file. Never ignore a nonempty one.
                ensure!(id == last && len == 0, "unsealed journal predecessor has a nonempty or nonfinal successor");
                break;
            }
            ensure!(len <= MAX_SEGMENT_BYTES && journal.bytes + len <= MAX_TOTAL_BYTES,
                "journal exceeds the bounded history limit");
            journal.segment_id = id;
            journal.segment_steps = 0;
            journal.segment_bytes = len;
            journal.sealed = false;
            journal.bytes += len;
            let mut reader = BufReader::new(file.try_clone()?);
            while let Some(line) = read_line(&mut reader, MAX_REQUEST + 1024)? {
                let record: Record = serde_json::from_slice(&line)?;
                journal.apply(record)?;
            }
            journal.file = file;
        }
        ensure!(!journal.sealed, "sealed journal segment is missing its successor; preserve the match");
        Ok(journal)
    }

    pub fn set_segment_limit(&mut self, limit: usize) -> Result<()> {
        ensure!((4..=100_000).contains(&limit), "journal segment steps must be 4..=100000");
        self.segment_limit = limit;
        Ok(())
    }

    pub fn segment_count(&self) -> u32 { self.segment_id + 1 }

    fn check(&self, record: &Record) -> Result<()> {
        ensure!(!self.sealed, "record after a sealed journal segment");
        match record {
            Record::Start { signature } => {
                ensure!(self.initial.is_none() && self.steps.is_empty() &&
                    matches!(signature, Signature::Ready { tick: 0, .. }), "invalid initial native boundary");
            }
            Record::Step { step } => {
                ensure!(self.initial.is_some() && !self.ended(), "step outside an active game");
                ensure!(self.steps.len() < MAX_STEPS, "bounded total replay history exhausted; archive the instance");
                ensure!(step.rng_sha256.as_deref().is_none_or(valid_digest), "invalid RNG receipt");
                validate_step(&step.request, &step.signature, self.frontier())?;
            }
            Record::Pause { .. } => {
                ensure!(self.initial.is_some() && !self.ended(), "pause outside an active game");
            }
            Record::Generation { generation } => {
                ensure!(self.generation.checked_add(1) == Some(*generation), "worker generation is not monotonic");
            }
            Record::Checkpoint { checkpoint } => {
                ensure!(self.steps.len() == checkpoint.prefix_steps
                    && self.steps.last().is_some_and(|s| matches!(s.signature, Signature::State { .. }))
                    && checkpoint.tick == self.frontier() && checkpoint.generation == self.generation
                    && crate::checkpoint::valid_receipt_name(&checkpoint.receipt)
                    && valid_digest(&checkpoint.receipt_sha256)
                    && !self.checkpoints.iter().any(|c| c.receipt == checkpoint.receipt),
                    "invalid checkpoint journal reference");
            }
            Record::CheckpointRejected { receipt, reason } => {
                ensure!(self.checkpoints.iter().any(|c| c.receipt == *receipt)
                    && !self.rejected_checkpoints.contains(receipt)
                    && !reason.is_empty() && reason.len() <= 4096, "invalid checkpoint rejection record");
            }
            Record::SegmentEnd { next, steps, tick } => {
                ensure!(self.segment_id.checked_add(1) == Some(*next)
                    && *steps == self.steps.len() && *tick == self.frontier(),
                    "invalid journal segment seal");
            }
        }
        Ok(())
    }

    fn apply(&mut self, record: Record) -> Result<()> {
        self.check(&record)?;
        match record {
            Record::Start { signature } => self.initial = Some(signature),
            Record::Step { step } => { self.steps.push(step); self.segment_steps += 1; }
            Record::Pause { paused } => self.paused = paused,
            Record::Generation { generation } => self.generation = generation,
            Record::Checkpoint { checkpoint } => self.checkpoints.push(checkpoint),
            Record::CheckpointRejected { receipt, .. } => { self.rejected_checkpoints.insert(receipt); }
            Record::SegmentEnd { .. } => self.sealed = true,
        }
        Ok(())
    }

    fn encoded(record: &Record) -> Result<Vec<u8>> {
        let mut bytes = serde_json::to_vec(record)?;
        bytes.push(b'\n');
        ensure!(bytes.len() <= MAX_REQUEST + 1024, "journal record exceeds size limit");
        Ok(bytes)
    }

    fn append_encoded(&mut self, record: Record, bytes: &[u8]) -> Result<()> {
        self.check(&record)?;
        ensure!(self.bytes + bytes.len() as u64 <= MAX_TOTAL_BYTES
            && self.segment_bytes + bytes.len() as u64 <= MAX_SEGMENT_BYTES,
            "bounded journal capacity exhausted; preserve the instance");
        self.file.write_all(bytes)?;
        self.bytes += bytes.len() as u64;
        self.segment_bytes += bytes.len() as u64;
        self.apply(record)
    }

    fn rotate(&mut self) -> Result<()> {
        let next = self.segment_id.checked_add(1).context("journal segment identity exhausted")?;
        let dir = self.manifest_path.parent().context("journal directory")?;
        let path = dir.join(segment_name(next));
        self.file.sync_data()?;
        let new_file = match OpenOptions::new().read(true).append(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let file = OpenOptions::new().read(true).append(true).open(&path)?;
                ensure!(file.metadata()?.len() == 0, "cannot reuse a nonempty successor");
                file
            }
            Err(error) => return Err(error.into()),
        };
        new_file.sync_all()?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        let seal = Record::SegmentEnd { next, steps: self.steps.len(), tick: self.frontier() };
        let bytes = Self::encoded(&seal)?;
        self.append_encoded(seal, &bytes)?;
        self.file.sync_data()?;
        self.file = new_file;
        self.segment_id = next;
        self.segment_bytes = 0;
        self.segment_steps = 0;
        self.sealed = false;
        Ok(())
    }

    fn append(&mut self, record: Record) -> Result<()> {
        self.check(&record)?;
        let bytes = Self::encoded(&record)?;
        if self.segment_steps >= self.segment_limit || self.segment_bytes + bytes.len() as u64 > ROTATE_BYTES {
            self.rotate()?;
        }
        self.append_encoded(record, &bytes)
    }

    pub fn start(&mut self, signature: Signature) -> Result<()> {
        self.append(Record::Start { signature })
    }

    pub fn step(&mut self, request: Value, signature: Signature, rng_sha256: Option<String>) -> Result<()> {
        self.append(Record::Step { step: Step { request, signature, rng_sha256 } })
    }

    pub fn checkpoint(&mut self, checkpoint: CheckpointRef) -> Result<()> {
        self.append(Record::Checkpoint { checkpoint })?;
        self.sync()
    }

    pub fn reject_checkpoint(&mut self, receipt: String, reason: &str) -> Result<()> {
        // Bound diagnostics by bytes even if the native message has Unicode.
        let reason: String = reason.chars().take(900).collect();
        self.append(Record::CheckpointRejected { receipt, reason })?;
        self.sync()
    }

    pub fn set_paused(&mut self, paused: bool) -> Result<()> {
        if self.paused != paused {
            self.append(Record::Pause { paused })?;
        }
        Ok(())
    }

    pub fn frontier(&self) -> u64 {
        self.steps.last().map_or_else(|| self.initial.as_ref().map_or(0, Signature::tick), |step| step.signature.tick())
    }

    pub fn ended(&self) -> bool {
        self.steps.last().is_some_and(|step| step.signature.ended())
    }

    pub fn next_generation(&mut self) -> Result<u64> {
        let generation = self.generation.checked_add(1).context("worker generation exhausted")?;
        self.append(Record::Generation { generation })?;
        self.sync()?;
        Ok(generation)
    }

    pub fn sync(&self) -> Result<()> {
        self.file.sync_data()?;
        Ok(())
    }
}

pub fn executable_hash(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 { break; }
        hash.update(&buffer[..n]);
    }
    let digest = hash.finalize();
    let mut text = String::with_capacity(64);
    for byte in digest.iter() {
        use std::fmt::Write as _;
        write!(text, "{byte:02x}")?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Launch, VERSION};
    use serde_json::json;

    struct TestDir(PathBuf);
    impl Drop for TestDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn test_dir() -> TestDir {
        TestDir(std::env::temp_dir().join(format!("vera20k-journal-{:016x}", crate::new_instance_id().unwrap())))
    }
    fn manifest() -> Manifest {
        Manifest { version: VERSION, instance: 1, executable_sha256: "a".repeat(64),
            launch: Launch { retail_dir: PathBuf::from("."), map: "test".into(), seed: 1,
                opponents: 2, spectate: true, local_demo:false, native_client:false, configured: None, max_ticks: None, batch_ticks: 1 } }
    }
    fn signature(tick: u64) -> Signature {
        Signature::State { tick, binary_frame: tick as u32, hash: format!("{tick:016x}") }
    }
    fn start(dir: &Path) -> Journal {
        let mut j = Journal::create(dir, manifest()).unwrap();
        j.set_segment_limit(4).unwrap();
        j.next_generation().unwrap();
        j.start(Signature::Ready { tick: 0, binary_frame: 0, hash: "0".repeat(16) }).unwrap();
        j
    }
    fn step(j: &mut Journal, tick: u64) {
        j.step(json!({"cmd":"tick","ticks":1}), signature(tick), Some("b".repeat(64))).unwrap();
    }

    #[test]
    fn rotation_retains_steps_and_checkpoint_references_and_refuses_missing_successor() {
        let dir = test_dir();
        let mut j = start(&dir.0);
        for tick in 1..=12 { step(&mut j, tick); }
        let reference = CheckpointRef { receipt: "checkpoint-1-12.json".into(), receipt_sha256: "c".repeat(64),
            prefix_steps: 12, tick: 12, generation: 1 };
        j.checkpoint(reference.clone()).unwrap();
        j.reject_checkpoint(reference.receipt.clone(), "test rejection").unwrap();
        j.set_paused(true).unwrap();
        j.sync().unwrap();
        let last = j.segment_id;
        assert!(last >= 2);
        drop(j);
        let j = Journal::open(&dir.0, &"a".repeat(64)).unwrap();
        assert_eq!(j.frontier(), 12);
        assert_eq!(j.steps.len(), 12);
        assert_eq!(j.steps[5].rng_sha256.as_deref(), Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"));
        assert_eq!(j.checkpoints, vec![reference.clone()]);
        assert!(j.rejected_checkpoints.contains(&reference.receipt));
        assert!(j.paused);
        drop(j);
        let from = dir.0.join(segment_name(last));
        let to = dir.0.join("held-segment");
        fs::rename(&from, &to).unwrap();
        assert!(Journal::open(&dir.0, &"a".repeat(64)).is_err());
        fs::rename(&to, &from).unwrap();
        assert!(Journal::open(&dir.0, &"a".repeat(64)).is_ok());
    }

    #[test]
    fn empty_unsealed_successor_is_reused_but_nonempty_one_is_refused() {
        let dir = test_dir();
        let mut j = start(&dir.0);
        for tick in 1..=4 { step(&mut j, tick); }
        j.sync().unwrap();
        drop(j);
        let path = dir.0.join(segment_name(1));
        File::create(&path).unwrap().sync_all().unwrap();
        let mut j = Journal::open(&dir.0, &"a".repeat(64)).unwrap();
        assert_eq!(j.segment_id, 0);
        j.set_segment_limit(4).unwrap();
        step(&mut j, 5);
        j.sync().unwrap();
        assert_eq!(j.segment_id, 1);
        drop(j);
        assert_eq!(Journal::open(&dir.0, &"a".repeat(64)).unwrap().frontier(), 5);
        fs::write(dir.0.join(segment_name(2)), b"unexpected\n").unwrap();
        assert!(Journal::open(&dir.0, &"a".repeat(64)).is_err());
    }
}
