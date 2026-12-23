// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Private host/worker protocol and the bounded replay evidence contract.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

pub const MAX_REQUEST: usize = 64 * 1024;
pub const MAX_REPLY: usize = 8 * 1024 * 1024;
pub const VERSION: u32 = 1;

pub fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    pub retail_dir: PathBuf,
    pub map: String,
    pub seed: u32,
    pub opponents: usize,
    pub spectate: bool,
    pub max_ticks: Option<u64>,
    pub batch_ticks: u32,
}

impl Launch {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.map.is_empty(), "map must not be empty");
        ensure!((1..=7).contains(&self.opponents), "opponents must be 1..=7");
        ensure!(!self.spectate || self.opponents >= 2, "AI observation needs at least two opponents");
        ensure!((1..=45).contains(&self.batch_ticks), "batch ticks must be 1..=45");
        ensure!(self.max_ticks != Some(0), "max ticks must be positive");
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub instance: u64,
    pub executable_sha256: String,
    pub launch: Launch,
}

impl Manifest {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.version == VERSION && self.instance != 0, "unsupported manifest");
        ensure!(self.executable_sha256.len() == 64 && self.executable_sha256.bytes().all(|b| b.is_ascii_hexdigit()), "invalid executable identity");
        self.launch.validate()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    pub id: u64,
    pub request: Value,
    #[serde(default)]
    pub rng_receipt: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub id: u64,
    pub event: Value,
    pub observer: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rng_sha256: Option<String>,
}

/// Only the result identity belongs in the recovery log, not the observer
/// payload, and only an accepted native order or committed/terminal step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Signature {
    Ready { tick: u64, binary_frame: u32, hash: String },
    State { tick: u64, binary_frame: u32, hash: String },
    Finished { tick: u64, binary_frame: u32, hash: String, reason: String },
    Queued { tick: u64 },
}

impl Signature {
    pub fn tick(&self) -> u64 {
        match self {
            Self::Ready { tick, .. } | Self::State { tick, .. }
            | Self::Finished { tick, .. } | Self::Queued { tick } => *tick,
        }
    }

    pub fn ended(&self) -> bool {
        matches!(self, Self::Finished { .. })
    }

    pub fn of(event: &Value) -> Result<Option<Self>> {
        let tag = event["event"].as_str().context("worker event tag")?;
        if tag == "error" {
            if event["fatal"].as_bool() == Some(false) {
                return Ok(None);
            }
            bail!("fatal native worker event: {}", event["message"]);
        }
        if tag == "queued" {
            return Ok(Some(Self::Queued { tick: event["tick"].as_u64().context("queued tick")? }));
        }
        let obs = &event["observation"];
        let tick = obs["tick"].as_u64().context("observation tick")?;
        let binary_frame = u32::try_from(obs["binary_frame"].as_u64().context("binary frame")?)?;
        let hash = obs["state_hash"].as_str().context("native state hash")?.to_owned();
        ensure!(hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()), "invalid native state hash");
        Ok(Some(match tag {
            "ready" => Self::Ready { tick, binary_frame, hash },
            "state" => Self::State { tick, binary_frame, hash },
            "finished" => Self::Finished {
                tick, binary_frame, hash,
                reason: event["reason"].as_str().context("terminal reason")?.to_owned(),
            },
            _ => bail!("unexpected worker event {tag}"),
        }))
    }
}

/// Verify that the worker's response corresponds to the requested native
/// operation and to the preceding committed frontier.
pub fn validate_step(request: &Value, result: &Signature, frontier: u64) -> Result<()> {
    match (request["cmd"].as_str(), result) {
        (Some("order"), Signature::Queued { tick }) => {
            ensure!(*tick == frontier, "order admitted at an unexpected frontier");
        }
        (Some("tick"), Signature::State { tick, .. }) => {
            let count = request["ticks"].as_u64().context("tick count")?;
            ensure!((1..=45).contains(&count) && frontier.checked_add(count) == Some(*tick), "native step advanced an unexpected count");
        }
        (Some("tick"), Signature::Finished { tick, .. }) => {
            let count = request["ticks"].as_u64().context("terminal tick count")?;
            ensure!((1..=45).contains(&count) && *tick >= frontier &&
                    frontier.checked_add(count).is_some_and(|last| *tick <= last), "terminal tick is outside the requested range");
        }
        _ => bail!("worker reply does not match the requested operation"),
    }
    Ok(())
}

pub fn read_line(reader: &mut impl BufRead, max: usize) -> Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    let n = reader.take((max + 1) as u64).read_until(b'\n', &mut bytes)?;
    if n == 0 {
        return Ok(None);
    }
    ensure!(n <= max && bytes.last() == Some(&b'\n'), "oversized or incomplete IPC record");
    Ok(Some(bytes))
}

pub fn write_line(out: &mut impl Write, value: &impl Serialize, max: usize) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() < max, "IPC record exceeds the configured limit");
    bytes.push(b'\n');
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn step_identity_rejects_a_phantom_frontier() {
        let order = json!({"cmd":"order","order":{"action":"stop","unit":1}});
        assert!(validate_step(&order, &Signature::Queued { tick: 9 }, 9).is_ok());
        assert!(validate_step(&order, &Signature::Queued { tick: 10 }, 9).is_err());
        let ticks = json!({"cmd":"tick","ticks":3});
        let state = |tick| Signature::State { tick, binary_frame: tick as u32, hash: "feedfacefeedface".into() };
        assert!(validate_step(&ticks, &state(12), 9).is_ok());
        assert!(validate_step(&ticks, &state(11), 9).is_err());
    }

    #[test]
    fn ipc_rejects_torn_and_oversized_lines() {
        assert!(read_line(&mut &b"abcd"[..], 4).is_err());
        assert!(read_line(&mut &b"abcd\n"[..], 4).is_err());
        assert_eq!(read_line(&mut &b"abc\n"[..], 4).unwrap(), Some(b"abc\n".to_vec()));
    }
}
