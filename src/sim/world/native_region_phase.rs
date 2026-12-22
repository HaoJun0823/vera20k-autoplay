// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Scoped regional scheduling of native actor admission and Foot movement
//! decisions. It is not a second Simulation, map replica, House writer, or
//! alternate locomotor.

use super::Simulation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRegionBatchReceipt {
    /// None means the physical Cell has no canonical allocated owner (or the
    /// candidate disappeared). Its normal native decision is still computed.
    pub owner: Option<u16>,
    pub computed: usize,
    /// Detached Dummy stamps force the original ordered world fallback.
    pub dummy_deferred: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeRegionMovementReceipt {
    pub candidates: usize,
    pub batches: Vec<NativeRegionBatchReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRegionAdmissionBatchReceipt {
    pub owner: Option<u16>,
    pub planned_or_waiting: usize,
    pub scans: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeRegionAdmissionReceipt {
    pub logic_entries: usize,
    pub batches: Vec<NativeRegionAdmissionBatchReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRegionPhaseReceipt {
    pub admission: NativeRegionAdmissionReceipt,
    pub movement: NativeRegionMovementReceipt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeRegionPhaseEvent {
    Begin { parallel_admitted: bool },
    AdmissionComputed(NativeRegionAdmissionReceipt),
    MovementComputed(NativeRegionMovementReceipt),
    End,
}

impl NativeRegionPhaseReceipt {
    /// Validate the observations before publishing any new frontier. A
    /// completed object pass with no movement candidates is valid too.
    pub fn from_events(events: &[NativeRegionPhaseEvent], regions: usize)
        -> Result<Self, String>
    {
        use NativeRegionPhaseEvent::*;
        let (admission, movement) = match events {
            [Begin { parallel_admitted: true }, AdmissionComputed(admission), End] =>
                (admission.clone(), NativeRegionMovementReceipt::default()),
            [Begin { parallel_admitted: true }, AdmissionComputed(admission), MovementComputed(movement), End] =>
                (admission.clone(), movement.clone()),
            _ => return Err("native regional object phase did not complete exactly once".into()),
        };
        let mut planned = 0usize;
        for batch in &admission.batches {
            if batch.planned_or_waiting == 0 || batch.scans > batch.planned_or_waiting
                || batch.owner.is_some_and(|owner| usize::from(owner) >= regions)
            {
                return Err("invalid native regional admission batch".into());
            }
            planned = planned.checked_add(batch.planned_or_waiting).ok_or("regional admission count overflow")?;
        }
        if planned != admission.logic_entries {
            return Err("native regional admission coverage mismatch".into());
        }
        let mut total = 0usize;
        for batch in &movement.batches {
            if batch.computed == 0 || batch.dummy_deferred > batch.computed
                || batch.owner.is_some_and(|owner| usize::from(owner) >= regions)
            {
                return Err("invalid native regional movement batch".into());
            }
            total = total.checked_add(batch.computed).ok_or("regional decision count overflow")?;
        }
        if total != movement.candidates {
            return Err("native regional movement decision coverage mismatch".into());
        }
        Ok(Self { admission, movement })
    }
}

impl Simulation {
    /// Do not silently switch RNG modes or bypass native sleep diagnostics
    /// to admit regional decisions.
    pub fn federation_regional_movement_available(&self) -> bool {
        self.turn_streams_separate() && !self.idle_sleep.check
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_region_phase_rejects_incomplete_and_foreign_receipts() {
        use NativeRegionPhaseEvent::*;
        let begin = Begin { parallel_admitted: true };
        let report = NativeRegionMovementReceipt {
            candidates: 3,
            batches: vec![
                NativeRegionBatchReceipt { owner: Some(0), computed: 2, dummy_deferred: 1 },
                NativeRegionBatchReceipt { owner: None, computed: 1, dummy_deferred: 0 },
            ],
        };
        let admission = NativeRegionAdmissionReceipt {
            logic_entries: 3,
            batches: vec![NativeRegionAdmissionBatchReceipt { owner: Some(0), planned_or_waiting: 3, scans: 1 }],
        };
        let ready = AdmissionComputed(admission.clone());
        assert_eq!(NativeRegionPhaseReceipt::from_events(&[begin.clone(), ready.clone(), End], 2).unwrap().movement,
            NativeRegionMovementReceipt::default());
        let measured = MovementComputed(report.clone());
        assert_eq!(NativeRegionPhaseReceipt::from_events(
            &[begin.clone(), ready.clone(), measured.clone(), End], 2).unwrap(), NativeRegionPhaseReceipt {
                admission: admission.clone(), movement: report.clone(),
            });
        assert!(NativeRegionPhaseReceipt::from_events(&[begin.clone(), End], 2).is_err());
        assert!(NativeRegionPhaseReceipt::from_events(&[begin.clone(), ready.clone(), measured.clone()], 2).is_err());
        assert!(NativeRegionPhaseReceipt::from_events(
            &[begin.clone(), ready.clone(), measured.clone(), measured, End], 2).is_err());
        assert!(NativeRegionPhaseReceipt::from_events(&[Begin { parallel_admitted: false }, ready.clone(), End], 2).is_err());
        let mut bad = report;
        bad.batches[0].owner = Some(2);
        assert!(NativeRegionPhaseReceipt::from_events(&[begin.clone(), ready.clone(), MovementComputed(bad.clone()), End], 2).is_err());
        bad.batches[0].owner = Some(0);
        bad.candidates += 1;
        assert!(NativeRegionPhaseReceipt::from_events(&[begin.clone(), ready, MovementComputed(bad), End], 2).is_err());
        let mut bad_admission = admission;
        bad_admission.logic_entries += 1;
        assert!(NativeRegionPhaseReceipt::from_events(&[begin, AdmissionComputed(bad_admission), End], 2).is_err());
    }
}
