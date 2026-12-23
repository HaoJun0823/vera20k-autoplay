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
    #[serde(default)]
    pub local_demo:bool,
    #[serde(default)]
    pub native_client:bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured: Option<vera20k_play_cli::play_cli::ConfiguredLaunch>,
    pub max_ticks: Option<u64>,
    pub batch_ticks: u32,
}

impl Launch {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.map.is_empty(), "map must not be empty");
        if let Some(config) = &self.configured {
            config.validate().map_err(anyhow::Error::msg)?;
            ensure!(config.session.selected_map_file.as_deref() == Some(self.map.as_str())
                && config.session.opponents.len() == self.opponents
                && config.session.local_player().is_observer() == self.spectate,
                "configured skirmish does not match manifest");
        }
        ensure!((1..=7).contains(&self.opponents), "opponents must be 1..=7");
        ensure!(!self.native_client || (self.local_demo && self.configured.is_some()), "native client requires configured private player");
        ensure!(!self.local_demo || !self.spectate, "local demo needs an active seat");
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
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub native_meta:Option<NativeMeta>,
    #[serde(skip)]
    pub native_bytes:Option<std::sync::Arc<Vec<u8>>>,
}

/// Optional binary tail immediately after one worker JSON-line reply. The
/// bounded length is checked before allocation and hash before publication.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeMeta {
    pub length:usize,
    pub sha256:String,
}
pub fn read_reply(input:&mut impl BufRead)->Result<Reply> {
    let line=read_line(input,MAX_REPLY)?.context("worker IPC closed")?;
    let mut reply:Reply=serde_json::from_slice(&line)?;
    if let Some(meta)=&reply.native_meta {
        ensure!(meta.length>0 && meta.length<=vera20k_util::util::watch_local::MAX_NATIVE_FRAME
            && valid_digest(&meta.sha256),"invalid private native tail header");
        let mut bytes=vec![0;meta.length];
        input.read_exact(&mut bytes)?;
        ensure!(vera20k_util::util::sha256::sha256_hex(&bytes)==meta.sha256,
            "private native tail digest differs");
        reply.native_bytes=Some(std::sync::Arc::new(bytes));
    }
    Ok(reply)
}
pub fn write_reply(output:&mut impl Write,reply:&Reply)->Result<()> {
    ensure!(match (&reply.native_meta,&reply.native_bytes) {
        (None,None)=>true,
        (Some(meta),Some(bytes))=>meta.length==bytes.len() && meta.length>0
            && meta.length<=vera20k_util::util::watch_local::MAX_NATIVE_FRAME && valid_digest(&meta.sha256),
        _=>false,
    },"invalid native tail metadata/bytes");
    write_line(output,reply,MAX_REPLY)?;
    if let Some(bytes)=&reply.native_bytes {
        output.write_all(bytes)?;
        output.flush()?;
    }
    Ok(())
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
    fn native_tail_keeps_binary_and_next_reply_separate() {
        let bytes=vec![0,10,13,255,10,45];
        let mut reply=Reply{id:9,event:json!({"event":"state"}),observer:None,rng_sha256:None,
            native_meta:Some(NativeMeta{length:bytes.len(),sha256:vera20k_util::util::sha256::sha256_hex(&bytes)}),
            native_bytes:Some(std::sync::Arc::new(bytes.clone()))};
        let mut wire=Vec::new();
        write_reply(&mut wire,&reply).unwrap();
        let end=wire.len();
        reply.id=10;reply.native_meta=None;reply.native_bytes=None;
        write_reply(&mut wire,&reply).unwrap();
        let mut reader=std::io::Cursor::new(&wire);
        let first=read_reply(&mut reader).unwrap();
        assert_eq!(first.native_bytes.as_deref(),Some(&bytes));
        assert_eq!(read_reply(&mut reader).unwrap().id,10);
        assert!(read_reply(&mut &wire[..end-1]).is_err());
        wire[end-1]^=1;
        assert!(read_reply(&mut &wire[..]).is_err());
    }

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
