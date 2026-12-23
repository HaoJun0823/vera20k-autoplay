// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Long-lived supervisor. Private admin stdin and UDP observer output remain
//! independent of the replaceable native worker's lifetime.

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};
use crate::checkpoint::RecoveryPlan;
use crate::journal::Journal;
use crate::protocol::{MAX_REQUEST, Reply, Signature, Work, read_line, read_reply, validate_step, write_line};
use crate::watch::Watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase { Starting, Running, Paused, Recovering, Ended, Faulted }
impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Starting => "starting", Self::Running => "running", Self::Paused => "paused",
            Self::Recovering => "recovering", Self::Ended => "ended", Self::Faulted => "faulted",
        }
    }
}

// A single private in-flight request. Pipe IO never blocks the control loop.
struct Process {
    child: Child,
    send: SyncSender<Work>,
    replies: Receiver<Result<Reply, String>>,
}
impl Process {
    fn spawn(exe: &Path, path: &Path) -> Result<Self> {
        let mut child = Command::new(exe).arg("--worker").arg(path)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
        let mut input = child.stdin.take().context("missing worker stdin")?;
        let mut output = BufReader::new(child.stdout.take().context("missing worker stdout")?);
        let (send, requests) = mpsc::sync_channel::<Work>(1);
        let (responses, replies) = mpsc::sync_channel(4);
        let sender = responses.clone();
        if let Err(error) = thread::Builder::new().name("dedicated-ipc-write".into()).spawn(move || {
            while let Ok(work) = requests.recv() {
                if let Err(error) = write_line(&mut input, &work, MAX_REQUEST) {
                    let _result = sender.try_send(Err(error.to_string()));
                    break;
                }
            }
        }) {
            let _killed = child.kill();
            let _reaped = child.wait();
            return Err(error.into());
        }
        if let Err(error) = thread::Builder::new().name("dedicated-ipc-read".into()).spawn(move || {
            loop {
                let reply = read_reply(&mut output).map_err(|error|error.to_string());
                let failed = reply.is_err();
                if responses.send(reply).is_err() || failed { break; }
            }
        }) {
            let _killed = child.kill();
            let _reaped = child.wait();
            return Err(error.into());
        }
        Ok(Self { child, send, replies })
    }

    fn terminate(&mut self) {
        // Only the child specifically spawned by this supervisor is owned here.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _killed = self.child.kill();
        }
        let _reaped = self.child.wait();
    }
}
impl Drop for Process {
    fn drop(&mut self) { self.terminate(); }
}

struct Flight { id: u64, request: Value, replay: bool, rng_required: bool, start: Instant }

pub struct Options {
    pub executable: PathBuf,
    pub health_timeout: Duration,
    pub max_restarts: u32,
    pub reset_on_failure: bool,
    pub checkpoint_recovery: bool,
    pub checkpoint_every_ticks: u64,
    pub checkpoint_retain: usize,
    pub journal_segment_steps: usize,
}

pub struct Host {
    options: Options,
    journal: Journal,
    watch: Watch,
    local:Option<crate::local::Local>,
    local_order:Option<(u64,SyncSender<Value>)>,
    process: Option<Process>,
    phase: Phase,
    generation: u64,
    next_id: u64,
    awaiting_ready: bool,
    spawned_at: Instant,
    flight: Option<Flight>,
    replay_at: Option<usize>,
    checkpoint_trial: Option<RecoveryPlan>,
    skip_checkpoint: bool,
    fallback_reason: Option<String>,
    recovery_started: Instant,
    last_recovery: Option<Value>,
    next_checkpoint_tick: u64,
    // During replay this holds NEW private state and is not published until
    // replay has verified the entire prior committed prefix.
    view: Option<Value>,
    local_state: Option<Value>,
    native_view: Option<crate::local::NativeView>,
    next_tick: Instant,
    next_watch: Instant,
    next_sync: Instant,
    durable_tick: u64,
    durable_steps: usize,
    failures: u32,
    healthy_steps: u32,
    restart_at: Instant,
    fault: Option<String>,
    operator_output: SyncSender<Value>,
    automatic_reset_used: bool,
}

fn operator_output() -> Result<SyncSender<Value>> {
    let (tx, rx) = mpsc::sync_channel::<Value>(32);
    let _writer = thread::Builder::new().name("dedicated-admin-output".into()).spawn(move || {
        let stdout = io::stdout();
        let mut out = stdout.lock();
        while let Ok(value) = rx.recv() {
            if serde_json::to_writer(&mut out, &value).is_err()
                || out.write_all(b"\n").is_err() || out.flush().is_err() { break; }
        }
    })?;
    Ok(tx)
}

impl Host {
    pub fn new(options: Options, mut journal: Journal, watch: Watch,local:Option<crate::local::Local>) -> Result<Self> {
        journal.set_segment_limit(options.journal_segment_steps)?;
        let next_checkpoint_tick = journal.checkpoints.last().map_or(0, |c| c.tick)
            .saturating_add(options.checkpoint_every_ticks);
        let now = Instant::now();
        let durable_tick = journal.frontier();
        let durable_steps = journal.steps.len();
        let generation = journal.generation;
        Ok(Self {
            options, journal, watch, local,local_order:None,process: None, phase: Phase::Starting,
            generation, next_id: 0, awaiting_ready: false, spawned_at: now,
            flight: None, replay_at: None, checkpoint_trial: None, skip_checkpoint: false,
            fallback_reason: None, recovery_started: now, last_recovery: None, next_checkpoint_tick,
            view: None, local_state: None, native_view:None,
            next_tick: now, next_watch: now, next_sync: now + Duration::from_secs(2),
            durable_tick, durable_steps, failures: 0, healthy_steps: 0,
            restart_at: now, fault: None, operator_output: operator_output()?, automatic_reset_used: false,
        })
    }

    fn emit(&self, value: Value) {
        // Admin output is local diagnostics, not a simulation barrier.
        let _sent = self.operator_output.try_send(value);
    }

    fn status(&self) -> Value {
        let (sent, dropped) = self.watch.counts();
        json!({
            "event":"status", "instance":self.journal.manifest.instance, "host_pid":std::process::id(),
            "worker_pid":self.process.as_ref().map(|p| p.child.id()), "generation":self.generation,
            "phase":self.phase.label(), "tick":self.journal.frontier(), "operation_in_flight":self.flight.is_some(),
            "durable_tick":self.durable_tick, "durable_steps":self.durable_steps,
            "journal_steps":self.journal.steps.len(), "restart_failures":self.failures,
            "observer_frames_sent":sent, "observer_frames_dropped":dropped, "observer_transport":self.watch.metrics(), "fault":self.fault,
            "automatic_reset_used":self.automatic_reset_used,
            "journal_segments":self.journal.segment_count(), "checkpoint_count":self.journal.checkpoints.len(),
            "checkpoint_recovery":self.options.checkpoint_recovery,
            "checkpoint_trial":self.checkpoint_trial.as_ref().map(|p| &p.reference),
            "last_recovery":self.last_recovery
        })
    }

    fn publish(&mut self) {
        let started=Instant::now();
        let live = matches!(self.phase, Phase::Running | Phase::Paused | Phase::Ended);
        // Do not publish state from a partially replayed worker. Explicit
        // recovering/faulted status datagrams contain no stale scene.
        let body = json!({
            "schema":"vera20k.dedicated.watch.v1", "instance":self.journal.manifest.instance,
            "generation":self.generation, "phase":self.phase.label(), "tick":self.journal.frontier(),
            "observer":if live { self.view.as_ref() } else { None },
        });
        if let Some(local)=self.local.as_mut() {
            let seat=if live && self.journal.manifest.launch.local_demo {
                self.local_state.as_ref().map(|v|json!({"house":v["house"],"factories":v["factories"],"build_options":v["build_options"],
                    "owned":v["units"].as_array().into_iter().flatten().filter_map(|u|u["id"].as_u64()).collect::<Vec<_>>() }))
            } else {None};
            let native=if live && self.journal.manifest.launch.native_client {
                self.native_view.clone()
            } else {None};
            let reason=if self.phase==Phase::Ended {
                self.journal.steps.last().and_then(|s|match &s.signature {
                    Signature::Finished{reason,..}=>Some(reason.clone()),_=>None,
                })
            } else {None};
            local.publish(body.clone(),seat,native,reason);
        }
        // The active-seat debug full view is private TCP-only. Otherwise the
        // existing observer/diagnostic feed remains unchanged.
        if !self.journal.manifest.launch.local_demo {
            self.watch.publish(self.journal.manifest.instance, self.generation, self.journal.frontier(), body);
        }
        self.watch.record_host_publish(started.elapsed());
        self.next_watch = Instant::now() + Duration::from_secs(1);
    }

    fn sync(&mut self) -> Result<()> {
        self.journal.sync()?;
        self.durable_tick = self.journal.frontier();
        self.durable_steps = self.journal.steps.len();
        self.next_sync = Instant::now() + Duration::from_secs(2);
        Ok(())
    }

    fn start_worker(&mut self) -> Result<()> {
        self.generation = self.journal.next_generation()?;
        self.view = None;
        self.local_state = None;
        self.native_view = None;
        self.next_id = 0;
        self.flight = None;
        self.replay_at = None;
        self.awaiting_ready = true;
        self.spawned_at = Instant::now();
        self.phase = if self.journal.initial.is_none() && self.failures == 0 { Phase::Starting } else { Phase::Recovering };
        self.process = Some(Process::spawn(&self.options.executable, &self.journal.manifest_path)?);
        self.emit(self.status());
        self.publish();
        Ok(())
    }

    fn fault(&mut self, reason: String) {
        drop(self.process.take());
        self.flight = None;
        self.awaiting_ready = false;
        self.replay_at = None;
        self.checkpoint_trial = None;
        self.phase = Phase::Faulted;
        self.fault = Some(reason);
        // Preserve a separate immutable diagnostic alongside the original log.
        // Never rewrite the replay journal to hide a failure.
        let diagnostic = (|| -> Result<()> {
            let dir = self.journal.manifest_path.parent().context("manifest has no directory")?;
            let id = crate::new_instance_id()?;
            let path = dir.join(format!("fault-{}-{id:016x}.json", self.generation));
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
            serde_json::to_writer_pretty(&mut file, &self.status())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(error) = diagnostic {
            eprintln!("could not persist fault diagnostic: {error:#}");
        }
        self.emit(self.status());
        self.publish();
    }

    fn reset_instance(&mut self, directory: &Path, instance: u64, reason: &str) -> Result<()> {
        let old_instance = self.journal.manifest.instance;
        let old_dir = self.journal.manifest_path.parent().context("manifest has no directory")?.to_path_buf();
        let mut manifest = self.journal.manifest.clone();
        manifest.instance = instance;
        // The old journal is NEVER overwritten or removed. Even an automatic
        // fallback is a different match identity and must rebase every view.
        let mut replacement = Journal::create(directory, manifest)?;
        replacement.set_segment_limit(self.options.journal_segment_steps)?;
        drop(self.process.take());
        self.journal = replacement;
        self.generation = 0;
        self.durable_tick = 0;
        self.durable_steps = 0;
        self.failures = 0;
        self.healthy_steps = 0;
        self.fault = None;
        self.checkpoint_trial = None;
        self.skip_checkpoint = false;
        self.fallback_reason = None;
        self.last_recovery = None;
        self.recovery_started = Instant::now();
        self.next_checkpoint_tick = self.options.checkpoint_every_ticks;
        self.phase = Phase::Starting;
        self.restart_at = Instant::now();
        self.view = None;
        self.local_state = None;
        self.native_view = None;
        self.emit(json!({"event":"instance_reset","old_instance":old_instance,"old_directory":old_dir,
            "new_instance":instance,"new_directory":directory,"reason":reason}));
        self.emit(self.status());
        self.publish();
        Ok(())
    }

    fn checkpoint_fallback(&mut self, reason: &str) -> bool {
        let Some(plan) = self.checkpoint_trial.take() else { return false; };
        drop(self.process.take());
        self.flight = None;
        self.replay_at = None;
        self.awaiting_ready = false;
        self.skip_checkpoint = true;
        self.fallback_reason = Some(reason.to_owned());
        self.fault = Some(reason.to_owned());
        // Permanently quarantine this reference in the retained journal.
        // A fresh child will start at zero, never continue from failed trial.
        if let Err(error) = self.journal.reject_checkpoint(plan.reference.receipt.clone(), reason) {
            self.fault(format!("checkpoint failed and rejection could not be saved: {error:#}; {reason}"));
            return true;
        }
        self.phase = Phase::Recovering;
        self.restart_at = Instant::now();
        self.emit(json!({"event":"checkpoint_fallback","reference":plan.reference,
            "reason":reason,"next":"initial_replay"}));
        self.emit(self.status());
        self.publish();
        true
    }

    fn recovery_failed(&mut self, reason: String) {
        if self.checkpoint_fallback(&reason) { return; }
        self.fault(reason.clone());
        if !self.options.reset_on_failure || self.automatic_reset_used { return; }
        // At most one opt-in clean reset per long-lived host process. If the
        // replacement hits the same failure, remain faulted for the operator.
        self.automatic_reset_used = true;
        let reset = (|| -> Result<()> {
            let instance = crate::new_instance_id()?;
            let old_dir = self.journal.manifest_path.parent().context("manifest has no directory")?;
            let parent = old_dir.parent().unwrap_or_else(|| Path::new("."));
            let directory = parent.join(format!("reset-{instance:016x}"));
            self.reset_instance(&directory, instance, &reason)
        })();
        if let Err(error) = reset {
            self.fault(format!("recovery failed; clean reset also failed: {error:#}; original: {reason}"));
        }
    }

    fn worker_failed(&mut self, reason: String) {
        if self.checkpoint_fallback(&reason) { return; }
        if self.phase != Phase::Recovering { self.recovery_started = Instant::now(); }
        drop(self.process.take());
        self.flight = None;
        self.replay_at = None;
        self.awaiting_ready = false;
        self.healthy_steps = 0;
        self.fault = Some(reason);
        // Preserve the last acknowledged journal prefix before recovery. The
        // uncertain in-flight operation was never published as committed.
        if let Err(error) = self.sync() {
            self.fault(format!("worker failed and journal sync failed: {error:#}"));
            return;
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures > self.options.max_restarts {
            self.recovery_failed(format!("restart budget exhausted: {}", self.fault.as_deref().unwrap_or("worker failed")));
            return;
        }
        self.phase = Phase::Recovering;
        self.restart_at = Instant::now() + Duration::from_millis(250u64 << self.failures.min(5));
        self.emit(self.status());
        self.publish();
    }

    fn send(&mut self, request: Value, replay: bool) -> Result<()> {
        ensure!(self.flight.is_none() && !self.awaiting_ready, "a worker request is already in flight");
        let id = self.next_id.checked_add(1).context("worker operation identity exhausted")?;
        let rng_required = if replay {
            self.replay_at.and_then(|at| self.journal.steps.get(at)).is_some_and(|step| step.rng_sha256.is_some())
        } else {
            self.options.checkpoint_recovery && matches!(request["cmd"].as_str(), Some("tick" | "order"))
        };
        let work = Work { id, request: request.clone(), rng_receipt: rng_required };
        ensure!(serde_json::to_vec(&work)?.len() < MAX_REQUEST, "worker request exceeds IPC limit");
        self.process.as_ref().context("no current worker")?.send.try_send(work)
            .map_err(|_| anyhow!("private worker request channel unavailable"))?;
        self.next_id = id;
        self.flight = Some(Flight { id, request, replay, rng_required, start: Instant::now() });
        Ok(())
    }

    fn capture(&mut self, reply: &Reply, signature: &Signature) -> Result<()> {
        if matches!(signature, Signature::Queued { .. }) {
            ensure!(reply.observer.is_none() && reply.native_meta.is_none(), "queued order cannot publish a new scene");
            return Ok(());
        }
        let view = reply.observer.as_ref().context("missing committed observer picture")?;
        ensure!(view["tick"].as_u64() == Some(signature.tick()), "observer picture belongs to a different tick");
        ensure!(reply.event["observation"]["tick"].as_u64() == Some(signature.tick()), "local observation belongs to a different tick");
        if let (Some(meta),Some(bytes))=(&reply.native_meta,&reply.native_bytes) {
            ensure!(self.journal.manifest.launch.native_client,"unsolicited native frame");
            self.native_view=Some(crate::local::NativeView{generation:self.generation,
                tick:signature.tick(),sha256:meta.sha256.clone(),bytes:bytes.clone()});
        }
        self.view = Some(view.clone());
        self.local_state = Some(reply.event["observation"].clone());
        Ok(())
    }

    fn finish_replay(&mut self) {
        self.replay_at = None;
        let trial = self.checkpoint_trial.take();
        let skipped = trial.as_ref().map_or(0, |p| p.reference.prefix_steps);
        let mode = if trial.is_some() { "checkpoint_tail" }
            else if self.journal.steps.is_empty() { "initial" } else { "initial_replay" };
        self.last_recovery = Some(json!({"mode":mode,"generation":self.generation,
            "checkpoint":trial.as_ref().map(|p| &p.reference),
            "prefix_steps_skipped":skipped, "tail_steps_verified":self.journal.steps.len()-skipped,
            "rng_witnessed_suffix":trial.is_some(),
            "fallback_reason":self.fallback_reason.take(),
            "elapsed_ms":self.recovery_started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64}));
        self.skip_checkpoint = false;
        self.phase = if self.journal.ended() { Phase::Ended } else if self.journal.paused { Phase::Paused } else { Phase::Running };
        self.fault = None;
        self.next_tick = Instant::now();
        self.emit(self.status());
        self.publish();
    }

    /// A protocol mismatch or deterministic replay divergence is not a reason
    /// to keep restarting blindly. The caller quarantines the instance.
    fn handle_reply(&mut self, reply: Reply) -> Result<()> {
        if self.awaiting_ready {
            ensure!(reply.id == 0, "worker did not return initial reply id");
            let signature = Signature::of(&reply.event)?.context("worker did not produce ready state")?;
            ensure!(matches!(signature, Signature::Ready { tick: 0, .. }), "worker did not start at the initial frontier");
            self.capture(&reply, &signature)?;
            if let Some(initial) = &self.journal.initial {
                ensure!(*initial == signature, "fresh native initialization differs from recovery manifest");
            } else {
                self.journal.start(signature)?;
                self.sync()?;
            }
            self.awaiting_ready = false;
            if self.journal.steps.is_empty() {
                self.finish_replay();
            } else if self.options.checkpoint_recovery && !self.skip_checkpoint {
                if let Some(plan) = crate::checkpoint::choose(&self.journal) {
                    let request = json!({"cmd":"restore_checkpoint","reference":plan.reference});
                    self.emit(json!({"event":"checkpoint_trial","reference":plan.reference,
                        "target_tick":self.journal.frontier()}));
                    self.checkpoint_trial = Some(plan);
                    self.send(request, false)?;
                } else {
                    self.replay_at = Some(0);
                }
            } else {
                self.replay_at = Some(0);
            }
            return Ok(());
        }
        let flight = self.flight.take().context("unsolicited worker reply")?;
        ensure!(flight.id == reply.id, "worker reply identity differs from the in-flight request");
        if flight.request["cmd"] == "restore_checkpoint" {
            let plan = self.checkpoint_trial.as_ref().context("checkpoint reply without trial")?;
            let signature = Signature::of(&reply.event)?.context("checkpoint restore rejected")?;
            ensure!(signature == plan.signature && reply.rng_sha256.as_ref() == Some(&plan.rng_sha256),
                "restored checkpoint differs from the recorded state/RNG");
            let prefix = plan.reference.prefix_steps;
            ensure!(prefix < self.journal.steps.len(), "checkpoint trial lacks a witnessed suffix");
            self.capture(&reply, &signature)?;
            self.replay_at = Some(prefix);
            return Ok(());
        }
        if flight.request["cmd"] == "checkpoint" {
            ensure!(!flight.replay && matches!(self.phase, Phase::Paused | Phase::Running) && reply.observer.is_none(),
                "unexpected checkpoint response");
            if reply.event["event"] == "error" {
                self.emit(json!({"event":"checkpoint_rejected","detail":reply.event}));
            } else {
                ensure!(reply.event["event"] == "checkpoint_candidate", "unexpected checkpoint reply");
                let result = (|| -> Result<(crate::journal::CheckpointRef, Value)> {
                    let name = flight.request["file"].as_str().context("checkpoint basename")?;
                    let candidate: crate::checkpoint::Candidate = serde_json::from_value(reply.event["candidate"].clone())?;
                    crate::checkpoint::admit(&self.journal, name, candidate)
                })();
                match result {
                    Ok((reference, event)) => {
                        // Receipt is on disk first; make its journal reference
                        // durable before reporting it or rotating old binaries.
                        self.journal.checkpoint(reference)?;
                        self.emit(event);
                        if self.options.checkpoint_every_ticks > 0 {
                            crate::checkpoint::prune_old_binaries(&self.journal, self.options.checkpoint_retain);
                        }
                    }
                    Err(error) => self.emit(json!({"event":"checkpoint_rejected","message":format!("{error:#}")})),
                }
            }
            return Ok(());
        }
        let Some(signature) = Signature::of(&reply.event)? else {
            ensure!(!flight.replay && flight.request["cmd"] == "order", "native step or recorded order was rejected");
            self.emit(json!({"event":"order_rejected","detail":reply.event}));
            return Ok(());
        };
        ensure!(if flight.rng_required {
            reply.rng_sha256.as_deref().is_some_and(crate::protocol::valid_digest)
        } else { reply.rng_sha256.is_none() }, "missing, invalid or unsolicited native RNG receipt");
        if flight.replay {
            let index = self.replay_at.context("replay operation without replay cursor")?;
            let expected = self.journal.steps.get(index).context("replay cursor exceeds the durable log")?;
            ensure!(expected.request == flight.request && expected.signature == signature
                && expected.rng_sha256 == reply.rng_sha256,
                "native replay divergence at journal step {index}, expected {:?}, got {:?}; rng_equal={}",
                expected.signature, signature, expected.rng_sha256 == reply.rng_sha256);
            self.capture(&reply, &signature)?;
            if index + 1 == self.journal.steps.len() {
                self.finish_replay();
            } else {
                self.replay_at = Some(index + 1);
            }
        } else {
            validate_step(&flight.request, &signature, self.journal.frontier())?;
            self.capture(&reply, &signature)?;
            let ended = signature.ended();
            let queued = matches!(signature, Signature::Queued { .. });
            // Publish only AFTER recording the operation and committed result.
            self.journal.step(flight.request, signature, reply.rng_sha256)?;
            if queued {
                self.emit(json!({"event":"order_admitted","tick":self.journal.frontier(),"durable":false}));
            } else {
                self.healthy_steps = self.healthy_steps.saturating_add(1);
                // Do not reset the retry budget immediately on a successful
                // restart. A child that crashes at the same next tick loops.
                if self.healthy_steps >= 50 { self.failures = 0; }
            }
            if ended {
                self.phase = Phase::Ended;
                self.sync()?;
                self.emit(self.status());
            }
            if !queued { self.publish(); }
        }
        Ok(())
    }

    fn local_error(reply:&SyncSender<Value>,message:&str) {
        let _sent=reply.try_send(json!({"kind":"error","message":message}));
    }

    fn poll_local(&mut self) -> bool {
        use crate::local::CallKind;
        // Bounded queue, settled native boundary and exact incarnation.
        if self.flight.is_some() && matches!(self.phase,Phase::Running|Phase::Paused) {return true;}
        let call=self.local.as_ref().and_then(|l|l.commands.try_recv().ok());
        let Some(call)=call else {return true;};
        if Instant::now()>call.expires || call.instance!=self.journal.manifest.instance
            || call.generation!=self.generation {
            Self::local_error(&call.reply,"expired or stale local command");return true;
        }
        let order=match call.command {
            CallKind::Admin(action) => {
                if self.journal.manifest.launch.configured.is_none() {
                    Self::local_error(&call.reply,"viewer administration requires configured desktop instance");
                    return true;
                }
                // Explicit allowlist, never general admin JSON, reset, or worker kill.
                match self.admin(json!({"cmd":action.as_str()})) {
                    Ok(keep_running) => {
                        let _=call.reply.try_send(json!({"kind":"admin_ok","action":action.as_str(),
                            "message":format!("{} accepted at tick {}",action.as_str(),self.journal.frontier())}));
                        if !keep_running { let _=call.delivered.recv_timeout(Duration::from_secs(1)); }
                        return keep_running;
                    }
                    Err(error) => { Self::local_error(&call.reply,&error.to_string());return true; }
                }
            }
            CallKind::Order(order)=>order,
        };
        if !self.journal.manifest.launch.local_demo
            || !matches!(self.phase,Phase::Running|Phase::Paused) || self.awaiting_ready
            || self.replay_at.is_some() {
            Self::local_error(&call.reply,"no active local seat");return true;
        }
        if order["action"]=="native_input" && !self.journal.manifest.launch.native_client {
            Self::local_error(&call.reply,"native player transport not enabled");return true;
        }
        let request=json!({"cmd":"order","order":order});
        if !matches!(serde_json::from_value::<vera20k_play_cli::play_cli::Request>(request.clone()),
            Ok(vera20k_play_cli::play_cli::Request::Order{..})) {
            Self::local_error(&call.reply,"invalid native order");return true;
        }
        match self.send(request,false) {
            Ok(())=>self.local_order=Some((self.next_id,call.reply)),
            Err(e)=>Self::local_error(&call.reply,&e.to_string()),
        }
        true
    }

    fn abandon_local(&mut self) {
        if let Some((_,reply))=self.local_order.take() {
            Self::local_error(&reply,"native outcome unknown; do not retransmit automatically");
        }
    }

    fn poll_worker(&mut self) {
        let Some(process) = self.process.as_mut() else { return; };
        match process.replies.try_recv() {
            Ok(Ok(reply)) => {
                if reply.event["event"] == "error" && reply.event["fatal"].as_bool() == Some(true) {
                    let reason = format!("fatal native frame: {}", reply.event["message"]);
                    if self.replay_at.is_some() {
                        self.recovery_failed(format!("replayed operation failed: {reason}"));
                    } else {
                        self.worker_failed(reason);
                    }
                    return;
                }
                let local_result=self.local_order.as_ref().filter(|(id,_)|*id==reply.id)
                    .map(|_|(reply.event["event"].as_str()==Some("queued"),reply.event["message"].as_str().unwrap_or("native order rejected").to_owned()));
                if let Err(error) = self.handle_reply(reply) {
                    self.abandon_local();
                    let reason = format!("worker protocol/recovery failure: {error:#}");
                    if self.phase == Phase::Recovering { self.recovery_failed(reason); } else { self.fault(reason); }
                } else if let Some((queued,message))=local_result {
                    if let Some((_,tx))=self.local_order.take() {
                        if queued {
                            let _sent=tx.try_send(json!({"kind":"admitted","tick":self.journal.frontier(),"durable":false}));
                        } else {Self::local_error(&tx,&message);}
                    }
                }
                return; // drain a queued terminal reply before testing exit
            }
            Ok(Err(error)) => {
                self.worker_failed(error);
                return;
            }
            Err(TryRecvError::Disconnected) => {
                self.worker_failed("worker IPC disconnected".into());
                return;
            }
            Err(TryRecvError::Empty) => {}
        }
        // Pipe EOF is also detected on the reader. Do not wait for a worker
        // response forever; configurable deadline permits large native ticks.
        let started = if self.awaiting_ready { Some(self.spawned_at) } else { self.flight.as_ref().map(|f| f.start) };
        let dead = match process.child.try_wait() {
            Ok(Some(status)) => Some(format!("worker exited: {status}")),
            Err(error) => Some(format!("worker process error: {error}")),
            Ok(None) => None,
        };
        if let Some(reason) = dead.or_else(|| started.filter(|t| t.elapsed() > self.options.health_timeout).map(|_| "worker response deadline elapsed".into())) {
            self.worker_failed(reason);
        }
    }

    fn schedule(&mut self) {
        if self.phase == Phase::Faulted { return; }
        if self.process.is_none() && Instant::now() >= self.restart_at {
            if let Err(error) = self.start_worker() { self.worker_failed(format!("worker startup failed: {error:#}")); }
            return;
        }
        if self.awaiting_ready || self.flight.is_some() || self.process.is_none() { return; }
        if let Some(index) = self.replay_at {
            // Replay uses native operation order, not wall-clock timing.
            let request = self.journal.steps[index].request.clone();
            if let Err(error) = self.send(request, true) { self.worker_failed(error.to_string()); }
            return;
        }
        if self.phase == Phase::Running && self.options.checkpoint_every_ticks > 0
            && self.journal.frontier() >= self.next_checkpoint_tick && self.live_checkpoint_boundary() {
            if let Err(error) = self.request_checkpoint() {
                self.fault(format!("automatic checkpoint could not be scheduled: {error:#}"));
            }
            return;
        }
        if self.phase == Phase::Running && Instant::now() >= self.next_tick {
            let ticks = self.journal.manifest.launch.batch_ticks;
            let interval = if let Some(cfg) = &self.journal.manifest.launch.configured {
                // Same 16 ms buckets as the offline frame pacer. Host speed 0
                // (uncapped offline) is deliberately capped on the persistent host.
                match cfg.session.options.game_speed {
                    0 => Duration::from_secs_f64(f64::from(ticks)/45.0),
                    8 => Duration::from_secs_f64(f64::from(ticks)/90.0),
                    n => Duration::from_millis(u64::from(ticks)*16*n.clamp(1,6) as u64),
                }
            } else {
                Duration::from_secs_f64(f64::from(ticks) / f64::from(vera20k_util::util::fixed_math::SIM_TICK_HZ))
            };
            self.next_tick = Instant::now() + interval;
            if let Err(error) = self.send(json!({"cmd":"tick","ticks":ticks}), false) {
                self.worker_failed(error.to_string());
            }
        }
    }

    fn live_checkpoint_boundary(&self) -> bool {
        self.journal.steps.last().is_some_and(|step| matches!(step.signature, Signature::State { .. }))
    }

    fn request_checkpoint(&mut self) -> Result<()> {
        ensure!(matches!(self.phase, Phase::Running | Phase::Paused) && self.flight.is_none()
            && !self.awaiting_ready && self.live_checkpoint_boundary(),
            "checkpoint requires a settled, committed live tick batch");
        self.next_checkpoint_tick = self.journal.frontier().saturating_add(self.options.checkpoint_every_ticks);
        self.sync()?;
        let name = format!("checkpoint-{}-{}-{:016x}.bin", self.generation,
            self.journal.steps.len(), crate::new_instance_id()?);
        self.send(json!({"cmd":"checkpoint","file":name}), false)
    }

    fn admin(&mut self, command: Value) -> Result<bool> {
        match command["cmd"].as_str().context("missing admin cmd")? {
            "status" => self.emit(self.status()),
            "state" => self.emit(json!({"event":"state","phase":self.phase.label(),
                "observation":if matches!(self.phase,Phase::Running|Phase::Paused|Phase::Ended) { self.local_state.as_ref() } else { None }})),
            "pause" | "resume" => {
                ensure!(matches!(self.phase, Phase::Running | Phase::Paused), "instance cannot change pause state");
                let paused = command["cmd"] == "pause";
                // Complete an already issued tick before considering the
                // pause frontier final. No new tick is scheduled while paused.
                self.journal.set_paused(paused).map_err(|e| {
                    self.fault(format!("cannot record pause state: {e:#}")); e
                })?;
                self.phase = if paused { Phase::Paused } else { Phase::Running };
                self.next_tick = Instant::now();
                self.emit(self.status());
                self.publish();
            }
            "save" => {
                ensure!(self.phase != Phase::Faulted, "faulted log is preserved for investigation");
                if let Err(error) = self.sync() {
                    self.fault(format!("save failed: {error:#}"));
                    return Err(error);
                }
                self.emit(json!({"event":"saved_replay_prefix","tick":self.durable_tick,"steps":self.durable_steps,"native_checkpoint":false}));
            }
            "checkpoint" => {
                ensure!(self.phase == Phase::Paused && self.flight.is_none() && !self.awaiting_ready,
                    "checkpoint requires a settled pause");
                self.request_checkpoint()?;
            }
            "order" => {
                ensure!(matches!(self.phase, Phase::Running | Phase::Paused) && !self.journal.manifest.launch.spectate,
                    "orders require an active non-observer local seat");
                ensure!(self.flight.is_none() && !self.awaiting_ready, "busy; retry private order");
                // Validate the private order against the existing CLI decoder
                // before forwarding. The native queue owns actual admission.
                let _: vera20k_play_cli::play_cli::Request = serde_json::from_value(command.clone())?;
                self.send(command, false)?;
            }
            "kill_worker" => {
                ensure!(self.process.is_some() && matches!(self.phase, Phase::Running | Phase::Paused),
                    "no running game worker to terminate");
                // Explicit local fault-injection command; never accessible on UDP.
                self.process.as_mut().context("no worker")?.child.kill()?;
                self.emit(json!({"event":"worker_kill_requested","generation":self.generation}));
            }
            "reset" => {
                ensure!(self.phase == Phase::Faulted, "reset is only allowed for a faulted instance");
                let dir = PathBuf::from(command["state_dir"].as_str().context("reset requires a NEW state_dir")?);
                self.reset_instance(&dir, crate::new_instance_id()?, "explicit administrator reset")?;
            }
            "stop" => {
                // Stop only the child we own. The confirmed prefix is kept
                // even if a tick was in flight when the administrator stopped.
                drop(self.process.take());
                if self.phase != Phase::Faulted { self.sync()?; }
                self.emit(json!({"event":"stopped","tick":self.journal.frontier()}));
                return Ok(false);
            }
            other => bail!("unknown admin command {other}"),
        }
        Ok(true)
    }

    pub fn run(mut self) -> Result<()> {
        let (tx, input) = mpsc::sync_channel::<Result<Value, String>>(32);
        let _admin = thread::Builder::new().name("dedicated-admin".into()).spawn(move || {
            let mut stdin = BufReader::new(io::stdin().lock());
            loop {
                let value = match read_line(&mut stdin, MAX_REQUEST) {
                    Ok(Some(line)) => serde_json::from_slice(&line).map_err(|e| e.to_string()),
                    Ok(None) => break, // No controller attached: keep the game alive.
                    Err(error) => { let _sent = tx.send(Err(error.to_string())); break; }
                };
                if tx.send(value).is_err() { break; }
            }
        })?;
        self.emit(self.status());
        loop {
            self.poll_worker();
            if self.local_order.is_some() && (self.flight.is_none() || !matches!(self.phase,Phase::Running|Phase::Paused)) {
                self.abandon_local();
            }
            for _ in 0..16 {
                match input.try_recv() {
                    Ok(Ok(command)) => match self.admin(command) {
                        Ok(false) => return Ok(()),
                        Ok(true) => {}
                        Err(error) => self.emit(json!({"event":"admin_error","message":format!("{error:#}")})),
                    },
                    Ok(Err(error)) => self.emit(json!({"event":"admin_error","message":error})),
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                }
            }
            if !self.poll_local() { return Ok(()); }
            self.schedule();
            if self.phase != Phase::Faulted && Instant::now() >= self.next_sync {
                if let Err(error) = self.sync() { self.fault(format!("journal sync failed: {error:#}")); }
            }
            if Instant::now() >= self.next_watch { self.publish(); }
            thread::sleep(Duration::from_millis(5));
        }
    }
}
