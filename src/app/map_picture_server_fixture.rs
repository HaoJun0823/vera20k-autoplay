//! DS-C1: trusted local checkpoint -> native tactical renderer witness.
//! Not a wire format, player save, or admission path for network input.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read, path::{Path, PathBuf}};

use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, SkirmishLaunchSession};

const MAX_METADATA: u64 = 64 * 1024;
const MAX_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
struct Manifest {
    version: u32,
    instance: u64,
    executable_sha256: String,
    launch: Launch,
}

#[derive(Deserialize)]
struct Launch {
    map: String,
    seed: u32,
    opponents: usize,
    spectate: bool,
}

#[derive(Deserialize)]
struct Receipt {
    version: u32,
    instance: u64,
    generation: u64,
    executable_sha256: String,
    manifest_sha256: String,
    prefix_steps: usize,
    candidate: Candidate,
}

#[derive(Deserialize)]
struct Candidate {
    file: String,
    bytes: u64,
    sha256: String,
    rng_sha256: String,
    signature: Signature,
}

#[derive(Deserialize, Serialize)]
struct Signature {
    event: String,
    tick: u64,
    binary_frame: u32,
    hash: String,
}

pub(super) struct ServerFixture {
    receipt: Receipt,
    launch: Launch,
    receipt_sha256: String,
    bytes: Option<Vec<u8>>,
    map_hash: u64,
    map_sha256: String,
    evidence: Option<Witness>,
}

#[derive(Serialize)]
struct Witness {
    fresh_tick: u64,
    restored_tick: u64,
    binary_frame: u32,
    state_hash: String,
    rng_sha256: String,
    stored_entities: usize,
}

fn sha(bytes: &[u8]) -> String {
    crate::util::sha256::sha256_hex(bytes)
}

fn digest(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.len() <= max, "fixture file size limit: {}", path.display());
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= max, "fixture grew above size limit");
    Ok(bytes)
}

fn valid_basename(name: &str) -> bool {
    name.starts_with("checkpoint-") && name.ends_with(".bin") && name.len() <= 128
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

pub(super) fn evidence_path(output: &Path) -> PathBuf {
    let mut name = output.as_os_str().to_owned();
    name.push(".ds-c1.json");
    PathBuf::from(name)
}

impl ServerFixture {
    pub(super) fn load(path: &Path, map: &str, map_hash: u64, map_sha256: &str) -> Result<Self> {
        let dir = path.parent().context("checkpoint receipt has no parent")?;
        let receipt_bytes = read_bounded(path, MAX_METADATA)?;
        let receipt: Receipt = serde_json::from_slice(&receipt_bytes)?;
        let manifest_bytes = read_bounded(&dir.join("manifest.json"), MAX_METADATA)?;
        let manifest: Manifest = serde_json::from_slice(&manifest_bytes)?;
        ensure!(receipt.version == 1 && manifest.version == 1
            && receipt.instance != 0 && receipt.instance == manifest.instance
            && receipt.generation != 0 && receipt.prefix_steps != 0
            && digest(&receipt.executable_sha256, 64)
            && receipt.executable_sha256 == manifest.executable_sha256
            && sha(&manifest_bytes) == receipt.manifest_sha256, "fixture manifest identity mismatch");
        let launch = manifest.launch;
        ensure!(launch.spectate && (2..=7).contains(&launch.opponents)
            && launch.map == map, "DS-C1 requires the same stock AI observer launch");
        let c = &receipt.candidate;
        ensure!(valid_basename(&c.file) && path.with_extension("bin").file_name()
            == Some(std::ffi::OsStr::new(&c.file)), "invalid fixture candidate basename");
        ensure!(c.bytes > 0 && c.bytes <= MAX_BYTES && digest(&c.sha256, 64)
            && digest(&c.rng_sha256, 64) && digest(&c.signature.hash, 16)
            && c.signature.event == "state" && c.signature.tick > 0, "invalid native frontier");
        let bytes = read_bounded(&dir.join(&c.file), MAX_BYTES)?;
        ensure!(bytes.len() as u64 == c.bytes && sha(&bytes) == c.sha256, "fixture digest mismatch");
        Ok(Self { receipt, launch, receipt_sha256: sha(&receipt_bytes), bytes: Some(bytes),
            map_hash, map_sha256: map_sha256.to_owned(), evidence: None })
    }

    pub(super) fn launch(&self) -> SkirmishLaunchSession {
        // Exactly the stock worker's DS-B2 opponent selection and observer slot.
        let countries = [LaunchCountry::Russia, LaunchCountry::Cuba, LaunchCountry::Libya,
            LaunchCountry::France, LaunchCountry::Germany, LaunchCountry::Korea, LaunchCountry::Iraq];
        let opponents: Vec<_> = countries[..self.launch.opponents].iter()
            .map(|&country| (country, AiDifficulty::Easy)).collect();
        let mut launch = crate::skirmish_launch::battle_session(&self.launch.map, &opponents);
        let local = &mut launch.humans[0];
        local.set_observer(true);
        local.slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
        launch
    }

    pub(super) fn seed(&self) -> u32 {
        self.launch.seed
    }

    fn verify(&self, sim: &Simulation) -> Result<()> {
        let signature = &self.receipt.candidate.signature;
        ensure!(sim.session().tick() == signature.tick
            && sim.session().binary_frame() == signature.binary_frame
            && format!("{:016x}", sim.state_hash()) == signature.hash
            && sha(&sim.server_checkpoint_rng_receipt()) == self.receipt.candidate.rng_sha256,
            "native server fixture signature/RNG differs");
        Ok(())
    }

    pub(super) fn restore(&mut self, runtime: &mut SimRuntime) -> Result<()> {
        let fresh_tick = runtime.simulation.session().tick();
        ensure!(fresh_tick == 0, "local scenario advanced before fixture admission: {fresh_tick}");
        let bytes = self.bytes.take().context("server fixture already consumed")?;
        let resources = &runtime.resources;
        let terrain = resources.terrain_template.as_ref().context("missing native terrain template")?.clone();
        let sim = Simulation::restore_server_checkpoint(
            &bytes, self.map_hash, &runtime.simulation, &resources.rules, terrain,
            vera20k_core::sim_drivers(),
        ).map_err(anyhow::Error::msg)?;
        self.verify(&sim)?;
        let signature = &self.receipt.candidate.signature;
        self.evidence = Some(Witness {
            fresh_tick,
            restored_tick: signature.tick,
            binary_frame: signature.binary_frame,
            state_hash: signature.hash.clone(),
            rng_sha256: self.receipt.candidate.rng_sha256.clone(),
            stored_entities: sim.entities().len(),
        });
        runtime.simulation = sim;
        Ok(())
    }

    pub(super) fn verify_frozen(&self, host: &crate::app::match_runtime::sim_host::SimHost) -> Result<()> {
        ensure!(host.has_picture_scene() && host.home_runtime().is_none() && !host.is_lent(),
            "server fixture escaped the immutable picture host");
        let sim = &host.runtime().context("missing frozen server scene")?.simulation;
        self.verify(sim)?;
        Ok(())
    }

    pub(super) fn finish(&self, host: &crate::app::match_runtime::sim_host::SimHost,
        output: &Path, width: u32, height: u32) -> Result<()> {
        self.verify_frozen(host)?;
        let witness = self.evidence.as_ref().context("missing admission witness")?;
        let png = read_bounded(output, MAX_BYTES)?;
        let json = serde_json::json!({
            "schema": 1, "kind": "trusted_local_native_server_picture",
            "instance": self.receipt.instance, "generation": self.receipt.generation,
            "prefix_steps": self.receipt.prefix_steps, "receipt_sha256": self.receipt_sha256,
            "checkpoint_sha256": self.receipt.candidate.sha256,
            "map": self.launch.map, "map_sha256": self.map_sha256,
            "seed": self.launch.seed, "witness": witness,
            "final_tick": host.committed_tick(), "local_ticks_advanced": 0,
            "frozen": true, "width": width, "height": height,
            "png_sha256": sha(&png),
        });
        let file = std::fs::OpenOptions::new().write(true).create_new(true)
            .open(evidence_path(output))?;
        serde_json::to_writer_pretty(&file, &json)?;
        file.sync_all()?;
        Ok(())
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::{ServerFixture, valid_basename, sha};

    #[test]
    fn rejects_nonlocal_candidate_names() {
        for name in ["../checkpoint-1.bin", "checkpoint-../x.bin", "checkpoint-x\\x.bin",
            "checkpoint-x.json", "/checkpoint-x.bin"] {
            assert!(!valid_basename(name));
        }
        assert!(valid_basename("checkpoint-1-2-abcd.bin"));
    }

    #[test]
    fn corrupted_candidate_fails_before_native_decode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("checkpoint-1-2.json");
        let manifest = serde_json::to_vec(&serde_json::json!({
            "version": 1, "instance": 1, "executable_sha256": "a".repeat(64),
            "launch": {"map":"Dustbowl.mmx", "seed":9, "opponents":2, "spectate":true}
        })).unwrap();
        std::fs::write(dir.path().join("manifest.json"), &manifest).unwrap();
        std::fs::write(path.with_extension("bin"), b"abc").unwrap();
        let receipt = serde_json::json!({
            "version":1, "instance":1, "generation":1, "prefix_steps":2,
            "executable_sha256":"a".repeat(64), "manifest_sha256":sha(&manifest),
            "candidate":{"file":"checkpoint-1-2.bin", "bytes":3, "sha256":"0".repeat(64),
                "rng_sha256":"b".repeat(64),
                "signature":{"event":"state", "tick":6, "binary_frame":6, "hash":"c".repeat(16)}}
        });
        std::fs::write(&path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let error = ServerFixture::load(&path, "Dustbowl.mmx", 0, "unused").err().unwrap();
        assert!(error.to_string().contains("fixture digest mismatch"));
    }

}
