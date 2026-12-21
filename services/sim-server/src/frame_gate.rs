// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11J: strict global commit fence for persistent regional owner threads.
//! Only frame metadata is shared. A completed native frame is not a global
//! commit until every owner has arrived. No client or shared-pool job waits
//! on this fence; only the dedicated owner threads may wait here.
//!
//! This is a whole-frame fence for independent simulations. Cross-region
//! causal phases/command batches must be added before shared-world gameplay.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::sync::atomic::{AtomicU64,Ordering};
use std::time::{Duration, Instant};

struct State {
    committed: u64,
    native_next: usize,
    arrived: u32,
    phase: u8,
    phase_arrived: u32,
    failure: Option<String>,
    stop_at: Option<u64>,
    last_commit:Option<Instant>,
    commit_interval:Duration,
}

struct Shared {
    mask: u32,
    serial_native: bool,
    limit: u64,
    state: Mutex<State>,
    stop_target:AtomicU64,
    changed: Condvar,
}

#[derive(Clone)]
pub(crate) struct Controller(Arc<Shared>);

impl Controller {
    pub(crate) fn new(owners: usize, limit: u64) -> Result<(Self, Vec<Owner>), String> {
        Self::with_serial_native(owners, limit, false)
    }

    pub(crate) fn with_serial_native(owners: usize, limit: u64, serial_native: bool) -> Result<(Self, Vec<Owner>), String> {
        if !(1..=32).contains(&owners) || limit == 0 {
            return Err("strict gate requires 1..=32 owners and a nonzero limit".into());
        }
        let shared = Arc::new(Shared {
            mask: u32::MAX >> (32 - owners),
            limit,
            serial_native,
            stop_target:AtomicU64::new(0),
            state: Mutex::new(State { committed: 0, native_next: 0, arrived: 0, phase: 0, phase_arrived: 0, failure: None, stop_at: None,last_commit:None,commit_interval:Duration::ZERO }),
            changed: Condvar::new(),
        });
        let tickets = (0..owners).map(|region| Owner {
            shared: Arc::clone(&shared),
            region,
            committed: 0,
            phase: 0,
            phase_wait: Duration::ZERO,
            commit_interval:Duration::ZERO,
            finished: false,
        }).collect();
        Ok((Self(shared), tickets))
    }

    pub(crate) fn committed(&self) -> u64 {
        self.0.lock().committed
    }

    pub(crate) fn abort(&self, reason: String) -> String {
        self.0.abort(reason)
    }

    /// Choose one common future frame while holding the same fence lock as
    /// commit. Owners may already be computing C+1; never interrupt it.
    pub(crate) fn request_stop(&self) -> u64 {
        let mut state = self.0.lock();
        let target = state.committed.saturating_add(1).min(self.0.limit);
        let target=*state.stop_at.get_or_insert(target);
        self.0.stop_target.store(target,Ordering::Release);target
    }
    pub(crate) fn stop_target(&self) -> Option<u64> {
        self.0.lock().stop_at
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // No simulation code or user callback executes under this lock.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn abort(&self, reason: String) -> String {
        let mut state = self.lock();
        if state.failure.is_none() {
            state.failure = Some(format!(
                "strict federation stopped at global frame {}: {reason}", state.committed
            ));
            self.changed.notify_all();
        }
        state.failure.clone().expect("failure set")
    }
}

/// Unique, non-cloneable owner ticket. An owner exiting, failing or unwinding
/// before the common limit cancels the entire fence and releases its peers.
pub(crate) struct Owner {
    shared: Arc<Shared>,
    region: usize,
    committed: u64,
    phase: u8,
    phase_wait: Duration,
    commit_interval:Duration,
    finished: bool,
}

impl Owner {
    pub(crate) fn fail(&self, reason: impl AsRef<str>) -> String {
        self.shared.abort(format!("region {}: {}", self.region, reason.as_ref()))
    }

    pub(crate) fn phase_wait(&self)->Duration{self.phase_wait}
    pub(crate) fn commit_interval(&self)->Duration{self.commit_interval}

    pub(crate) fn stopped_at_boundary(&self) -> bool {
        let target=self.shared.stop_target.load(Ordering::Acquire);
        target!=0&&self.committed>=target
    }
    pub(crate) fn check_next(&self, frame: u64) -> Result<(), String> {
        let state = self.shared.lock();
        if let Some(error) = &state.failure {
            return Err(error.clone());
        }
        if self.finished || self.committed != state.committed
            || self.committed.checked_add(1) != Some(frame) || frame > self.shared.limit || state.stop_at.is_some_and(|target| frame > target)
        {
            drop(state);
            return Err(self.fail(format!("invalid frame permit {frame}")));
        }
        Ok(())
    }

    /// Conditional pre-step rendezvous. All owners must use the same phase
    /// plan, fixed at the previous committed frame. No public tick advances.
    pub(crate) fn phase(&mut self, frame:u64, phase:u8) -> Result<(),String> {
        let started=Instant::now();
        let mut state=self.shared.lock();
        let bit=1u32 << self.region;
        if let Some(error)=&state.failure {return Err(error.clone());}
        if self.finished || self.committed!=state.committed
            || self.committed.checked_add(1)!=Some(frame) || frame>self.shared.limit
            || self.phase.checked_add(1)!=Some(phase) || state.phase.checked_add(1)!=Some(phase)
            || state.arrived!=0 || state.phase_arrived & bit!=0 {
            drop(state);return Err(self.fail("invalid regional pre-step phase"));
        }
        state.phase_arrived|=bit;
        if state.phase_arrived==self.shared.mask{
            state.phase=phase;state.phase_arrived=0;self.shared.changed.notify_all();
        }
        while state.phase<phase {
            if let Some(error)=&state.failure{return Err(error.clone());}
            state=self.shared.changed.wait(state).unwrap_or_else(|e|e.into_inner());
        }
        if let Some(error)=&state.failure{return Err(error.clone());}
        self.phase=phase;
        self.phase_wait+=started.elapsed();
        Ok(())
    }

    /// Benchmark-only ordered native-step permit. No mutex is retained while
    /// the simulation executes. Pre/post phases and the global commit are unchanged.
    pub(crate) fn begin_native(&self, frame: u64) -> Result<Duration, String> {
        if !self.shared.serial_native { return Ok(Duration::ZERO); }
        let start = Instant::now();
        let mut state = self.shared.lock();
        loop {
            if let Some(error) = &state.failure { return Err(error.clone()); }
            if state.committed.checked_add(1) != Some(frame) || state.native_next > self.region {
                drop(state);
                return Err(self.fail("invalid serialized native permit"));
            }
            if state.native_next == self.region { return Ok(start.elapsed()); }
            state = self.shared.changed.wait(state).unwrap_or_else(|e|e.into_inner());
        }
    }

    pub(crate) fn end_native(&self, frame: u64) -> Result<(), String> {
        if !self.shared.serial_native { return Ok(()); }
        let mut state = self.shared.lock();
        if let Some(error) = &state.failure { return Err(error.clone()); }
        if state.committed.checked_add(1) != Some(frame) || state.native_next != self.region {
            drop(state);
            return Err(self.fail("invalid serialized native release"));
        }
        state.native_next += 1;
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Native step finished, and native tick has already been validated.
    /// Last arrival commits the frame; early arrivals park until commit or
    /// failure. A fast owner cannot start the next native step before this
    /// returns. Waiting time is measured separately from host work.
    pub(crate) fn arrive(&mut self, frame: u64) -> Result<Duration, String> {
        self.arrive_with(frame, |_| Ok(()))
    }

    /// Last owner runs a bounded metadata-only commit, before releasing peers.
    /// Callers must never call back into this gate or acquire a native world.
    pub(crate) fn arrive_with(&mut self, frame: u64,
        commit: impl FnOnce(u64) -> Result<(), String>) -> Result<Duration, String> {
        let started = Instant::now();
        let mut state = self.shared.lock();
        if let Some(error) = &state.failure {
            return Err(error.clone());
        }
        let bit = 1u32 << self.region;
        if self.finished || self.committed != state.committed
            || self.committed.checked_add(1) != Some(frame) || frame > self.shared.limit
            || self.phase!=state.phase || state.phase_arrived!=0
            || state.arrived & bit != 0
            || (self.shared.serial_native && state.native_next <= self.region)
        {
            drop(state);
            return Err(self.fail(format!("invalid arrival {frame}")));
        }
        state.arrived |= bit;
        if state.arrived == self.shared.mask {
            if let Err(error) = commit(frame) {
                drop(state);
                return Err(self.fail(error));
            }
            let now=Instant::now();
            let previous=state.last_commit.replace(now);
            state.commit_interval=previous.map_or(Duration::ZERO,|previous|now.saturating_duration_since(previous));
            state.committed = frame;
            state.arrived = 0;
            state.native_next = 0;
            state.phase = 0;
            self.shared.changed.notify_all();
        }
        // A subsequent failure cannot invalidate an already committed frame.
        // Never reinterpret the uncommitted suffix as completed.
        while state.committed < frame {
            if let Some(error) = &state.failure {
                return Err(error.clone());
            }
            state = self.shared.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        self.commit_interval=state.commit_interval;
        self.committed = frame;
        self.phase = 0;
        Ok(started.elapsed()+std::mem::take(&mut self.phase_wait))
    }

    pub(crate) fn finish(&mut self) -> Result<(), String> {
        let state=self.shared.lock();
        let clean=state.failure.is_none() && self.committed==state.committed
            && (self.committed==self.shared.limit || state.stop_at==Some(self.committed));
        drop(state);
        if !clean { return Err(self.fail("owner exited before common limit")); }
        self.finished = true;
        Ok(())
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if !self.finished {
            self.fail("owner dropped before clean completion");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn serialized_native_order_and_abort() {
        let (_, owners) = Controller::with_serial_native(3, 2, true).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let tasks: Vec<_> = owners.into_iter().rev().map(|mut owner| {
            let seen = seen.clone();
            thread::spawn(move || {
                for frame in 1..=2 {
                    owner.check_next(frame).unwrap();
                    owner.phase(frame, 1).unwrap();
                    owner.begin_native(frame).unwrap();
                    seen.lock().unwrap().push((frame, owner.region));
                    owner.end_native(frame).unwrap();
                    owner.arrive(frame).unwrap();
                }
                owner.finish().unwrap();
            })
        }).collect();
        for t in tasks { t.join().unwrap(); }
        assert_eq!(*seen.lock().unwrap(), vec![(1,0),(1,1),(1,2),(2,0),(2,1),(2,2)]);
        let (control, mut owners) = Controller::with_serial_native(2, 1, true).unwrap();
        let waiting = owners.pop().unwrap();
        let task = thread::spawn(move || waiting.begin_native(1).unwrap_err());
        drop(owners);
        assert!(task.join().unwrap().contains("global frame 0"));
        assert_eq!(control.committed(),0);
    }

    #[test]
    fn stop_finishes_inflight_frame_for_every_owner() {
        let (control, owners)=Controller::new(2,10).unwrap();
        let (tx,rx)=mpsc::channel();
        let (resume_tx,resume_rx)=mpsc::channel();
        let mut owners=owners.into_iter();
        let mut a=owners.next().unwrap();
        let mut b=owners.next().unwrap();
        let t=thread::spawn(move ||{
            a.check_next(1).unwrap();
            tx.send(()).unwrap();resume_rx.recv().unwrap();
            a.arrive(1).unwrap();assert!(a.stopped_at_boundary());a.finish().unwrap();
        });
        rx.recv().unwrap();
        assert_eq!(control.request_stop(),1);
        assert_eq!(control.request_stop(),1);
        b.check_next(1).unwrap();resume_tx.send(()).unwrap();
        b.arrive(1).unwrap();assert!(b.stopped_at_boundary());b.finish().unwrap();
        t.join().unwrap();assert_eq!(control.committed(),1);
    }

    #[test]
    fn conditional_pre_step_phases_do_not_publish_ticks() {
        let(control,owners)=Controller::new(3,2).unwrap();
        let tasks:Vec<_>=owners.into_iter().map(|mut owner|{
            let control=control.clone();
            thread::spawn(move||{
                owner.check_next(1).unwrap();
                for phase in 1..=3{owner.phase(1,phase).unwrap();assert_eq!(control.committed(),0);}
                owner.arrive(1).unwrap();
                owner.check_next(2).unwrap();
                owner.arrive(2).unwrap();owner.finish().unwrap();
            })
        }).collect();
        for task in tasks{task.join().unwrap();}
        assert_eq!(control.committed(),2);
    }

    #[test]
    fn every_owner_observes_the_same_wall_commit_interval(){
        let (_,owners)=Controller::new(4,3).unwrap();
        let tasks:Vec<_>=owners.into_iter().map(|mut owner|thread::spawn(move||{
            let mut intervals=Vec::new();
            for frame in 1..=3{
                owner.check_next(frame).unwrap();
                owner.arrive(frame).unwrap();
                intervals.push(owner.commit_interval());
            }
            owner.finish().unwrap();intervals
        })).collect();
        let intervals:Vec<_>=tasks.into_iter().map(|t|t.join().unwrap()).collect();
        assert_eq!(intervals[0][0],Duration::ZERO);
        assert!(intervals.iter().all(|v|v==&intervals[0]));
    }

    #[test]
    fn fast_owner_cannot_advance_past_slow_owner() {
        let (control, mut owners) = Controller::new(2, 2).unwrap();
        let mut slow = owners.pop().unwrap();
        let mut fast = owners.pop().unwrap();
        let (tx, rx) = mpsc::channel();
        let task = thread::spawn(move || {
            fast.check_next(1).unwrap();
            tx.send(0).unwrap();
            fast.arrive(1).unwrap();
            tx.send(1).unwrap();
            fast.check_next(2).unwrap();
            fast.arrive(2).unwrap();
            fast.finish().unwrap();
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 0);
        assert!(rx.recv_timeout(Duration::from_millis(30)).is_err());
        assert_eq!(control.committed(), 0);
        slow.check_next(1).unwrap();
        slow.arrive(1).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
        slow.check_next(2).unwrap();
        slow.arrive(2).unwrap();
        slow.finish().unwrap();
        task.join().unwrap();
        assert_eq!(control.committed(), 2);
    }

    #[test]
    fn dropped_owner_releases_waiter_without_false_commit() {
        let (control, mut owners) = Controller::new(2, 1).unwrap();
        let other = owners.pop().unwrap();
        let mut first = owners.pop().unwrap();
        let task = thread::spawn(move || first.arrive(1).unwrap_err());
        drop(other);
        assert!(task.join().unwrap().contains("global frame 0"));
        assert_eq!(control.committed(), 0);
    }

    #[test]
    fn cancellation_and_invalid_arrivals_preserve_common_prefix() {
        let (control, mut owners) = Controller::new(1, 3).unwrap();
        let mut owner = owners.pop().unwrap();
        owner.arrive(1).unwrap();
        assert!(owner.arrive(3).unwrap_err().contains("global frame 1"));
        assert!(owner.check_next(2).is_err());
        assert_eq!(control.committed(), 1);
        assert!(control.abort("later error".into()).contains("invalid arrival 3"));
    }

    #[test]
    fn all_32_owners_have_distinct_mask_bits() {
        let (control, owners) = Controller::new(32, 1).unwrap();
        let tasks: Vec<_> = owners.into_iter().map(|mut owner| thread::spawn(move || {
            owner.arrive(1).unwrap();
            owner.finish().unwrap();
        })).collect();
        for task in tasks { task.join().unwrap(); }
        assert_eq!(control.committed(), 1);
    }

    #[test]
    fn cancellation_releases_waiter_even_without_owner_drop() {
        let (control, mut owners) = Controller::new(2, 1).unwrap();
        let other = owners.pop().unwrap();
        let mut first = owners.pop().unwrap();
        let task = thread::spawn(move || first.arrive(1).unwrap_err());
        control.abort("requested stop".into());
        assert!(task.join().unwrap().contains("requested stop"));
        drop(other);
    }
}
