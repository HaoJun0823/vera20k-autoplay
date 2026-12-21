// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12D: authoritative frame/command contract, not a client wire protocol.
//! Native commands are trusted, process-local and use the native ID space.
//! The experimental federation still uses its existing global-ID Intent.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use vera20k_core::sim::command::Command;
use crate::{AuthorityHost, LocalClient, LoadConfig, RunConfig, RunReport};
use crate::engine::{self, Engine};
use crate::host::Driver;
use crate::stock_oracle::{Oracle, OracleReport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admission {
    pub sequence: u64,
    pub frame: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend { NativeStock, RegionalExperimental }

/// An admission reserves a frame, not a successful gameplay action.
pub trait SessionAuthority {
    type Order;
    fn backend(&self) -> Backend;
    fn committed(&self) -> Result<u64, String>;
    fn admit(&self, sequence: u64, order: Self::Order) -> Result<Admission, String>;
}

/// C+1 may already be executing. Both backends reserve C+2 under their
/// respective commit locks. Clients cannot block advancement by withholding ACKs.
pub(crate) fn target_frame(committed: u64, limit: Option<u64>) -> Result<u64, String> {
    committed.checked_add(2).filter(|f| limit.is_none_or(|n| *f <= n))
        .ok_or_else(|| "no future command frame".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    /// Accepted into the native receiver; not proof of eventual action success.
    NativeQueued,
    NativeRefused,
    /// Run ended or failed without committing the reserved frame.
    NotCommitted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub admission: Admission,
    pub disposition: Disposition,
}

const MAX_BATCH: usize = 128;
const MAX_OUTSTANDING: usize = 4096;

struct Pending { admission: Admission, command: Command }

struct Book {
    committed: u64,
    limit: Option<u64>,
    sequence: u64,
    pending: BTreeMap<u64, Vec<Pending>>,
    in_flight: Vec<Receipt>,
    receipts: Vec<Receipt>,
    closed: bool,
}
impl Book {
    fn new(limit: Option<u64>) -> Self {
        Self { committed: 0, limit, sequence: 0, pending: BTreeMap::new(),
            in_flight: Vec::new(), receipts: Vec::new(), closed: false }
    }
    fn admit(&mut self, sequence: u64, command: Command) -> Result<Admission, String> {
        if self.closed { return Err("session is stopping".into()); }
        if self.sequence.checked_add(1) != Some(sequence) {
            return Err("duplicate or out-of-order client sequence".into());
        }
        if matches!(&command, Command::SynchronizedRecord { .. }) {
            return Err("raw synchronized records are not trusted session orders".into());
        }
        let frame = target_frame(self.committed, self.limit)?;
        if self.pending.get(&frame).is_some_and(|v| v.len() >= MAX_BATCH) {
            return Err("command frame full".into());
        }
        if self.receipts.len() + self.in_flight.len()
            + self.pending.values().map(Vec::len).sum::<usize>() >= MAX_OUTSTANDING {
            return Err("receipt backlog full; drain before submitting".into());
        }
        let admission = Admission { sequence, frame };
        self.pending.entry(frame).or_default().push(Pending { admission, command });
        self.sequence = sequence;
        Ok(admission)
    }
    fn finish(&mut self) {
        self.closed = true;
        self.receipts.extend(self.in_flight.drain(..).map(|r| Receipt {
            disposition: Disposition::NotCommitted, ..r
        }));
        for pending in std::mem::take(&mut self.pending).into_values().flatten() {
            self.receipts.push(Receipt { admission: pending.admission,
                disposition: Disposition::NotCommitted });
        }
        self.receipts.sort_unstable_by_key(|r| r.admission.sequence);
    }
}
#[derive(Clone)]
pub(crate) struct Owner(Arc<Mutex<Book>>);
impl Owner {
    fn lock(&self) -> Result<MutexGuard<'_, Book>, String> {
        self.0.lock().map_err(|_| "stock session state poisoned".into())
    }
    pub(crate) fn begin(&self, engine: &mut Engine, frame: u64) -> Result<(), String> {
        // Native admission and frame execution take place outside the lock.
        let pending = {
            let mut b = self.lock()?;
            if b.committed.checked_add(1) != Some(frame) || !b.in_flight.is_empty() {
                return Err("stock session frame reservation mismatch".into());
            }
            let pending = b.pending.remove(&frame).unwrap_or_default();
            // Reserve all removed tickets before releasing the lock; do not
            // temporarily free backlog capacity during native admission.
            b.in_flight = pending.iter().map(|p| Receipt {
                admission: p.admission, disposition: Disposition::NotCommitted
            }).collect();
            pending
        };
        let results: Vec<_> = pending.into_iter().map(|p| Receipt {
            admission: p.admission,
            disposition: if engine.submit(p.command) { Disposition::NativeQueued }
                else { Disposition::NativeRefused },
        }).collect();
        self.lock()?.in_flight = results;
        Ok(())
    }
    pub(crate) fn commit(&self, frame: u64) -> Result<(), String> {
        let mut b = self.lock()?;
        if b.committed.checked_add(1) != Some(frame)
            || b.in_flight.iter().any(|receipt| receipt.admission.frame != frame)
        {
            return Err("stock session committed frame mismatch".into());
        }
        let receipts = std::mem::take(&mut b.in_flight);
        b.receipts.extend(receipts);
        b.committed = frame;
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        self.lock()?.finish();
        Ok(())
    }
}

/// One trusted local seat. No renderer, connection or ACK is needed to run.
/// Callers may drain receipts or request stop from another thread.
pub struct StockClient { owner: Owner, control: LocalClient }
impl SessionAuthority for StockClient {
    type Order = Command;
    fn backend(&self) -> Backend { Backend::NativeStock }
    fn committed(&self) -> Result<u64, String> { Ok(self.owner.lock()?.committed) }
    fn admit(&self, sequence: u64, order: Command) -> Result<Admission, String> {
        self.owner.lock()?.admit(sequence, order)
    }
}
impl StockClient {
    pub fn take_receipts(&self) -> Result<Vec<Receipt>, String> {
        Ok(std::mem::take(&mut self.owner.lock()?.receipts))
    }
    pub fn request_stop(&self) {
        if let Ok(mut book) = self.owner.lock() { book.closed = true; }
        self.control.request_stop();
    }
}

/// Original Battle loader, original native runtime, unchanged rule policy.
/// The regional backend is not yet a stock implementation.
pub struct StockSession {
    host: Option<AuthorityHost>,
    owner: Owner,
    run: RunConfig,
    oracle: Option<Oracle>,
    probe_actor: Option<u64>,
    residency_at: Option<u64>,
}
pub(crate) fn validate_stock_config(config:&LoadConfig,mode_id:i32)
    ->Result<vera20k_core::skirmish_launch::SkirmishLaunchMode,String>
{
    use crate::Difficulty;
    if !matches!(mode_id, 1 | 2) {
        return Err("stock solo oracle supports Battle=1 and FreeForAll=2; other native mode rosters are not implemented".into());
    }
    let mode = vera20k_core::skirmish_launch::SkirmishLaunchMode::stock(mode_id)
        .ok_or("unknown native stock mode ID")?;
    if config.fixed_ffa || config.passive_local || !matches!(config.difficulty, Difficulty::Hard)
        || [config.region_flights, config.region_anims, config.region_events,
            config.region_receivers, config.region_damage, config.region_volley,
            config.region_actors, config.region_active, config.region_joint_crossings,
            config.region_joint_claims, config.region_buildings, config.region_planning,
            config.region_post, config.region_fused, config.region_occupancy,
            config.region_claims].into_iter().any(|x| x)
    {
        return Err("stock session requires active local seat, Original Hard AI and no experimental flags".into());
    }
    Ok(mode)
}

pub(crate) fn validate_stock_runtime(config:&LoadConfig,
    runtime:&vera20k_core::sim::runtime::SimRuntime,
    mode:&vera20k_core::skirmish_launch::SkirmishLaunchMode)->Result<(),String>
{
    let rules = &runtime.resources.rules;
    // Effective per-game switches are separate from build capabilities.
    if rules.ares() || rules.phobos() || rules.npatch() || rules.npatch_fixes()
        || rules.fixes_original_bugs()
        || vera20k_core::rules::compatibility::RulesCompatibility::default()
            != vera20k_core::rules::compatibility::RulesCompatibility::Retail
    {
        return Err("stock session requires Retail build and all extension/fix switches off".into());
    }
    let sim = &runtime.simulation;
    if sim.session().multiplayer_mode_class() != Some(mode.class) {
        return Err("native launch did not retain requested stock mode class".into());
    }
    // Check the actual seated controllers, not only the CLI label.
    for index in 0..config.computers {
        let name = vera20k_core::skirmish_launch::computer_house_name(index);
        let house = sim.houses().order().iter()
            .find(|&&id| sim.resolve(id) == name)
            .and_then(|id| sim.houses().get(id))
            .ok_or_else(|| format!("stock AI seat missing: {name}"))?;
        if house.is_human() || house.difficulty().table_index() != 0
            || house.ai_profile() != vera20k_core::rules::vera_ai::AiProfile::Original
        {
            return Err(format!("stock AI seat {name} does not use Original Hard"));
        }
    }
    Ok(())
}

impl StockSession {
    pub fn load(config: &LoadConfig, run: RunConfig, oracle_interval: Option<u64>)
        -> Result<(Self, StockClient), String>
    {
        Self::load_mode(config, run, 1, oracle_interval)
    }

    /// Select an actual native Battle or FreeForAll catalog row. Other mode
    /// admission/rosters are not part of the fixed solo skirmish reference.
    pub fn load_mode(config: &LoadConfig, run: RunConfig, mode_id: i32, oracle_interval: Option<u64>)
        -> Result<(Self, StockClient), String>
    {
        let mode = validate_stock_config(config,mode_id)?;
        let (runtime, map_hash) = engine::load_stock_mode(config, mode.clone())?;
        validate_stock_runtime(config,&runtime,&mode)?;
        let sim = &runtime.simulation;
        let oracle = oracle_interval.map(|interval|
            Oracle::new(&runtime, config, run, map_hash, interval, &mode)).transpose()?;
        let probe_actor = sim.entities().iter_sorted().find(|(_, entity)|
            Some(entity.owner()) == sim.session().current_house() && entity.locomotor.is_some()
        ).map(|(id, _)| id);
        let (host, control) = AuthorityHost::new(runtime)?;
        let owner = Owner(Arc::new(Mutex::new(Book::new(run.max_frames.map(|n| n.get())))));
        let client = StockClient { owner: owner.clone(), control };
        Ok((Self { host: Some(host), owner, run, oracle, probe_actor, residency_at: None }, client))
    }
    /// Deterministic native-ID smoke fixture only; no global-ID assumption.
    pub fn probe_actor(&self) -> Option<u64> { self.probe_actor }

    /// Run a separate zero-turn native residency diagnostic at this committed
    /// frontier, before the next native frame. No timing/equivalence claim.
    pub fn set_residency_audit(&mut self, frame: u64) -> Result<(), String> {
        if self.oracle.is_none() || self.run.max_frames.is_none_or(|n| frame >= n.get()) {
            return Err("residency audit requires oracle and frontier below finite frame limit".into());
        }
        self.residency_at = Some(frame);
        Ok(())
    }

    pub fn run(mut self) -> Result<(RunReport, Option<OracleReport>), String> {
        let host = self.host.take().ok_or("stock session already consumed")?;
        let result = host.run_stock_session(self.run, &self.owner, self.oracle.take(), self.residency_at);
        // Cancel reservations even after native failure or an early outcome.
        self.owner.finish()?;
        result
    }
}
impl Drop for StockSession {
    fn drop(&mut self) {
        // Also close a client whose owner is dropped before running.
        let _ = self.owner.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stop_order() -> Command { Command::Stop { entity_id: 1 } }

    #[test]
    fn reserves_two_ahead_and_never_reuses_sequence() {
        let mut b = Book::new(Some(4));
        assert_eq!(b.admit(1, stop_order()).unwrap(), Admission { sequence: 1, frame: 2 });
        assert!(b.admit(1, stop_order()).is_err());
        assert!(b.admit(3, stop_order()).is_err());
        b.committed = 3;
        assert!(b.admit(2, stop_order()).is_err());
        assert_eq!(b.sequence, 1);
    }
    #[test]
    fn uncommitted_tickets_cancel_and_admission_closes() {
        let mut b = Book::new(None);
        let a = b.admit(1, stop_order()).unwrap();
        b.finish();
        assert_eq!(b.receipts, vec![Receipt { admission: a, disposition: Disposition::NotCommitted }]);
        assert!(b.admit(2, stop_order()).is_err());
    }
    #[test]
    fn commit_releases_only_current_frame_tickets() {
        let owner = Owner(Arc::new(Mutex::new(Book::new(None))));
        {
            let mut b = owner.lock().unwrap();
            let a = b.admit(1, stop_order()).unwrap();
            b.pending.remove(&a.frame);
            b.in_flight.push(Receipt { admission: a, disposition: Disposition::NativeQueued });
            b.committed = 1;
        }
        assert!(owner.commit(3).is_err());
        owner.commit(2).unwrap();
        let b = owner.lock().unwrap();
        assert_eq!(b.committed, 2);
        assert_eq!(b.receipts.len(), 1);
        assert!(b.in_flight.is_empty());
    }

    #[test]
    fn frame_capacity_is_explicit_and_sequence_not_consumed() {
        let mut b = Book::new(None);
        for seq in 1..=MAX_BATCH as u64 { b.admit(seq, stop_order()).unwrap(); }
        assert!(b.admit(MAX_BATCH as u64 + 1, stop_order()).is_err());
        assert_eq!(b.sequence, MAX_BATCH as u64);
        assert!(target_frame(u64::MAX, None).is_err());
    }
}
