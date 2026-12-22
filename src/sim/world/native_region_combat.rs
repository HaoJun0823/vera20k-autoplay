// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Canonical region compute receipts and an ordered audit of the native
//! combat receiver. Region jobs never own a mutable House, damage receiver,
//! projectile constructor, event queue, or warhead implementation.

#[cfg(test)]
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::{intern::InternedId, projectile::{ProjectileCoord, ProjectileDetonation}};
use std::collections::{BTreeMap, VecDeque};

pub use vera20k_sim_base::sim::region_compute::{
    RegionComputeBatch as NativeCombatBatch, RegionComputeReceipt as NativeCombatPlans,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeBulletDecision {
    Waiting,
    Pure { destination: Option<u16> },
    // Empty centers is an expiry, not a damage delivery.
    Prepared,
    Deferred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeBulletPlanRow {
    pub id: u64,
    pub flight_owner: Option<u16>,
    pub decision: NativeBulletDecision,
    pub predicted_centers: Vec<Option<u16>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeBulletPlans {
    pub compute: NativeCombatPlans,
    /// Actual joined terminal queues. A single known predicted center can
    /// use its region; unknown/multi-center/expiry/deferred use None.
    pub terminal_mailboxes: Vec<NativeCombatBatch>,
    // Original Logic order. Repeated IDs are separate native visits, not
    // an invitation to invent a second projectile identity.
    pub rows: Vec<NativeBulletPlanRow>,
}

impl NativeBulletPlanRow {
    /// Outer None = no terminal work. Inner None = the ordered global
    /// fallback (not a guessed owner). A mailbox classifies a prediction,
    /// never the authoritative set of targets affected by a warhead.
    pub(crate) fn terminal_mailbox(&self) -> Option<Option<u16>> {
        match self.decision {
            NativeBulletDecision::Waiting | NativeBulletDecision::Pure { .. } => None,
            NativeBulletDecision::Deferred => Some(None),
            NativeBulletDecision::Prepared => Some(self.predicted_centers.first().copied().flatten()
                .filter(|center| self.predicted_centers.iter().all(|&owner| owner == Some(*center)))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeBulletDispatch {
    Removed,
    ReusePrepared,
    ReplanPrepared,
    Deferred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeImpactRoute {
    pub detonation: ProjectileDetonation,
    /// True registered Bullet launch Cell, if the Bullet still exists.
    pub launch_owner: Option<u16>,
    pub center_owner: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeDamageTarget {
    Entity(u64),
    Terrain(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReceiverRoute {
    pub target: NativeDamageTarget,
    pub attacker: Option<u64>,
    pub attacker_owner: Option<u16>,
    pub receiver_owner: Option<u16>,
    pub warhead: InternedId,
    /// Receiver input, not a predicted HP loss.
    pub requested_damage: i32,
    pub health_before: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeRegionCombatEvent {
    FirePlans(NativeCombatPlans),
    FlightPlans(NativeBulletPlans),
    FlightDispatch { id: u64, outcome: NativeBulletDispatch },
    FlightEnd,
    ImpactBegin(NativeImpactRoute),
    ImpactEnd { projectile_id: u64 },
    ReceiverBegin(NativeReceiverRoute),
    ReceiverEnd { target: NativeDamageTarget, returned_damage: i32, health_after: Option<i32> },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeRegionCombatReceipt {
    pub events: Vec<NativeRegionCombatEvent>,
    pub cross_region_flights: usize,
    pub cross_region_impacts: usize,
    /// Receivers in another canonical region relative to their containing
    /// impact center, or to a known attacker for direct receiver calls.
    pub cross_region_receivers: usize,
}

fn known_cross(a: Option<u16>, b: Option<u16>) -> bool {
    matches!((a,b), (Some(a),Some(b)) if a != b)
}

fn valid_owner(owner: Option<u16>, regions: usize) -> bool {
    owner.is_none_or(|o| usize::from(o) < regions)
}

fn validated_counts(report: &NativeCombatPlans, regions: usize) -> Result<BTreeMap<Option<u16>, usize>, String> {
    let mut counts = BTreeMap::<Option<u16>, usize>::new();
    let mut total = 0usize;
    for batch in &report.batches {
        if batch.decisions == 0 || !valid_owner(batch.owner, regions) {
            return Err("invalid canonical combat batch".into());
        }
        total = total.checked_add(batch.decisions).ok_or("combat count overflow")?;
        let count = counts.entry(batch.owner).or_default();
        *count = count.checked_add(batch.decisions).ok_or("combat owner count overflow")?;
    }
    if total != report.candidates {
        return Err("canonical combat decision coverage mismatch".into());
    }
    Ok(counts)
}

impl NativeRegionCombatReceipt {
    /// Check phase/dispatch coverage and nested native receiver boundaries
    /// before publishing the frame. Neither these records nor predicted
    /// impact centers are executable damage messages.
    pub fn from_events(events: Vec<NativeRegionCombatEvent>, regions: usize, movement: usize)
        -> Result<Self, String>
    {
        use NativeRegionCombatEvent::*;
        enum Scope { Impact(u64, Option<u16>), Receiver(NativeDamageTarget) }
        let mut scopes = Vec::new();
        let mut seen_fire = false;
        let mut seen_flight = false;
        let mut flight_open = false;
        let mut pending = VecDeque::new();
        let mut receipt = Self::default();
        for event in &events {
            match event {
                FirePlans(plans) => {
                    if seen_fire || seen_flight || plans.candidates != movement || movement == 0 {
                        return Err("unexpected native regional fire phase".into());
                    }
                    validated_counts(plans, regions)?;
                    seen_fire = true;
                }
                FlightPlans(plans) => {
                    if seen_flight || (movement != 0 && !seen_fire) || plans.rows.is_empty()
                        || plans.rows.len() != plans.compute.candidates {
                        return Err("unexpected native regional flight phase".into());
                    }
                    let counts = validated_counts(&plans.compute, regions)?;
                    let mut observed = BTreeMap::new();
                    let mut mailboxes = BTreeMap::new();
                    for row in &plans.rows {
                        if row.id == 0 || !valid_owner(row.flight_owner, regions)
                            || row.predicted_centers.iter().any(|&o| !valid_owner(o, regions))
                            || (!matches!(row.decision, NativeBulletDecision::Prepared) && !row.predicted_centers.is_empty()) {
                            return Err("invalid canonical projectile decision".into());
                        }
                        *observed.entry(row.flight_owner).or_insert(0usize) += 1;
                        if let Some(mailbox) = row.terminal_mailbox() {
                            *mailboxes.entry(mailbox).or_insert(0usize) += 1;
                        }
                        match row.decision {
                            NativeBulletDecision::Pure { destination } => {
                                if !valid_owner(destination, regions) { return Err("foreign flight destination".into()); }
                                receipt.cross_region_flights += usize::from(known_cross(row.flight_owner, destination));
                            }
                            NativeBulletDecision::Prepared => pending.push_back((row.id, true)),
                            NativeBulletDecision::Deferred => pending.push_back((row.id, false)),
                            NativeBulletDecision::Waiting => {}
                        }
                    }
                    if counts != observed { return Err("canonical projectile owner coverage mismatch".into()); }
                    let joined = NativeCombatPlans { candidates: pending.len(), batches: plans.terminal_mailboxes.clone() };
                    if validated_counts(&joined, regions)? != mailboxes {
                        return Err("canonical projectile mailbox coverage mismatch".into());
                    }
                    seen_flight = true;
                    flight_open = true;
                }
                FlightDispatch { id, outcome } => {
                    let Some((expected, prepared)) = pending.pop_front() else {
                        return Err("unexpected/duplicate native projectile dispatch".into());
                    };
                    let valid_outcome = match outcome {
                        NativeBulletDispatch::Removed => true,
                        NativeBulletDispatch::ReusePrepared | NativeBulletDispatch::ReplanPrepared => prepared,
                        NativeBulletDispatch::Deferred => !prepared,
                    };
                    if !flight_open || expected != *id || !scopes.is_empty() || !valid_outcome {
                        return Err("native projectile dispatch order or plan kind mismatch".into());
                    }
                }
                FlightEnd => {
                    if !flight_open || !pending.is_empty() || !scopes.is_empty() {
                        return Err("incomplete native projectile dispatch".into());
                    }
                    flight_open = false;
                }
                ImpactBegin(route) => {
                    if !valid_owner(route.launch_owner, regions) || !valid_owner(route.center_owner, regions) {
                        return Err("foreign native impact owner".into());
                    }
                    receipt.cross_region_impacts += usize::from(known_cross(route.launch_owner, route.center_owner));
                    scopes.push(Scope::Impact(route.detonation.projectile_id, route.center_owner));
                }
                ImpactEnd { projectile_id } => {
                    if !matches!(scopes.pop(), Some(Scope::Impact(id, _)) if id == *projectile_id) {
                        return Err("unbalanced native impact continuation".into());
                    }
                }
                ReceiverBegin(route) => {
                    if !valid_owner(route.attacker_owner, regions) || !valid_owner(route.receiver_owner, regions) {
                        return Err("foreign native damage receiver owner".into());
                    }
                    let impact = scopes.iter().rev().find_map(|scope| match scope {
                        Scope::Impact(_, center) => Some(*center),
                        Scope::Receiver(_) => None,
                    });
                    let source = impact.unwrap_or(route.attacker_owner);
                    receipt.cross_region_receivers += usize::from(known_cross(source, route.receiver_owner));
                    scopes.push(Scope::Receiver(route.target));
                }
                ReceiverEnd { target, .. } => {
                    if !matches!(scopes.pop(), Some(Scope::Receiver(t)) if t == *target) {
                        return Err("unbalanced native damage receiver continuation".into());
                    }
                }
            }
        }
        if seen_fire != (movement != 0) || flight_open || !pending.is_empty() || !scopes.is_empty() {
            return Err("incomplete native regional combat frame".into());
        }
        receipt.events = events;
        Ok(receipt)
    }
}

/// Canonicalization follows the native signed lepton -> CellStruct query,
/// not the optional 64x64 storage region or a projected viewport cell.
pub(crate) fn projectile_owner(coord: ProjectileCoord,
    owner: &dyn Fn(u16, u16) -> Option<u16>) -> Option<u16>
{
    use crate::util::lepton::split_lepton_axis;
    owner(split_lepton_axis(coord.x).0, split_lepton_axis(coord.y).0)
}

pub(crate) use vera20k_sim_base::sim::region_compute::compute_by_region;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize,Ordering};

    fn plans(rows: &[(Option<u16>,usize)]) -> NativeCombatPlans {
        NativeCombatPlans {
            candidates: rows.iter().map(|(_,n)| n).sum(),
            batches: rows.iter().map(|&(owner,decisions)|NativeCombatBatch{owner,decisions}).collect(),
        }
    }

    #[test]
    fn native_region_combat_receipt_counts_reject_bad_external_receipts() {
        let accepted = plans(&[(None, 1), (Some(0), 2), (Some(0), 3)]);
        let counts = validated_counts(&accepted, 1).unwrap();
        assert_eq!(counts.get(&None), Some(&1));
        assert_eq!(counts.get(&Some(0)), Some(&5));
        assert!(validated_counts(&plans(&[(Some(1), 1)]), 1).is_err());
        assert!(validated_counts(&plans(&[(None, 0)]), 1).is_err());
        let mut missing = accepted;
        missing.candidates += 1;
        assert!(validated_counts(&missing, 1).is_err());
        let overflow = NativeCombatPlans {
            candidates: usize::MAX,
            batches: vec![
                NativeCombatBatch { owner: None, decisions: usize::MAX },
                NativeCombatBatch { owner: None, decisions: 1 },
            ],
        };
        assert!(validated_counts(&overflow, 1).is_err());
    }

    #[test]
    fn native_region_combat_jobs_restore_original_indices_and_bound_dummy() {
        let dummy=SharedCellDummy::default();
        dummy.stamp_coord(8,8);
        let before=dummy.state_words();
        let len=1027;
        let owners:Vec<_>=(0..len).map(|i| if i%5==0{None}else{Some((i%2) as u16)}).collect();
        let calls:Vec<_>=(0..len).map(|_|AtomicUsize::new(0)).collect();
        let (ordered,receipt)=compute_by_region(&owners,128,&dummy,|detached,index|{
            calls[index].fetch_add(1,Ordering::Relaxed);
            let (answer,stamped)=detached.scope_stamps(||{
                if index%2==0{dummy.stamp_coord(31,32);}
                index*7
            });
            (answer,stamped)
        });
        assert_eq!(dummy.state_words(),before);
        assert_eq!(receipt.candidates,len);
        assert!(receipt.batches.iter().all(|b|b.decisions<=128));
        let counts=validated_counts(&receipt, 2).unwrap();
        for owner in [None,Some(0),Some(1)]{
            assert_eq!(counts[&owner],owners.iter().filter(|&&x|x==owner).count());
        }
        for (index,(answer,stamp)) in ordered.into_iter().enumerate(){
            assert_eq!((answer,stamp),(index*7,index%2==0));
            assert_eq!(calls[index].load(Ordering::Relaxed),1);
        }
        let (empty,report)=compute_by_region::<usize>(&[],128,&dummy,|_,_|panic!("empty job"));
        assert!(empty.is_empty()&&report.batches.is_empty());
    }

    #[test]
    fn native_region_combat_terminal_join_rejects_missing_duplicate_and_foreign() {
        use NativeRegionCombatEvent::*;
        let flight=FlightPlans(NativeBulletPlans{
            compute:plans(&[(Some(0),2),(Some(1),1),(None,1)]),
            terminal_mailboxes:plans(&[(Some(0),1),(None,1)]).batches,
            rows:vec![
                NativeBulletPlanRow{id:7,flight_owner:Some(0),decision:NativeBulletDecision::Pure{destination:Some(1)},predicted_centers:vec![]},
                NativeBulletPlanRow{id:42,flight_owner:Some(1),decision:NativeBulletDecision::Prepared,predicted_centers:vec![Some(0)]},
                NativeBulletPlanRow{id:3,flight_owner:Some(0),decision:NativeBulletDecision::Waiting,predicted_centers:vec![]},
                NativeBulletPlanRow{id:1,flight_owner:None,decision:NativeBulletDecision::Deferred,predicted_centers:vec![]},
            ],
        });
        let fire=FirePlans(plans(&[(Some(0),2)]));
        let first=FlightDispatch{id:42,outcome:NativeBulletDispatch::ReplanPrepared};
        let second=FlightDispatch{id:1,outcome:NativeBulletDispatch::Deferred};
        let valid=vec![fire.clone(),flight.clone(),first.clone(),second.clone(),FlightEnd];
        let r=NativeRegionCombatReceipt::from_events(valid.clone(),2,2).unwrap();
        assert_eq!(r.cross_region_flights,1);
        assert_eq!(r.cross_region_impacts,0,"prediction is not an actual impact");
        assert!(NativeRegionCombatReceipt::from_events(valid.clone(),2,3).is_err());
        for change in [vec![fire.clone(),flight.clone(),second.clone(),first.clone(),FlightEnd],
                       vec![fire.clone(),flight.clone(),first.clone(),FlightEnd],
                       vec![fire.clone(),flight.clone(),first.clone(),first,second.clone(),FlightEnd],
                       vec![fire.clone(),flight.clone(),FlightDispatch{id:42,outcome:NativeBulletDispatch::Deferred},second,FlightEnd]] {
            assert!(NativeRegionCombatReceipt::from_events(change,2,2).is_err());
        }
        let mut wrong_mailbox=valid.clone();
        let FlightPlans(batch)=&mut wrong_mailbox[1] else{unreachable!()};
        batch.terminal_mailboxes[0].owner=Some(1);
        assert!(NativeRegionCombatReceipt::from_events(wrong_mailbox,2,2).is_err());
        let mut foreign=valid;
        let FlightPlans(batch)=&mut foreign[1] else{unreachable!()};
        batch.rows[0].flight_owner=Some(2);
        assert!(NativeRegionCombatReceipt::from_events(foreign,2,2).is_err());
    }

    #[test]
    fn native_region_combat_mailboxes_do_not_guess_impact_owners() {
        let mut row=NativeBulletPlanRow{
            id:1,flight_owner:Some(0),decision:NativeBulletDecision::Prepared,predicted_centers:vec![],
        };
        assert_eq!(row.terminal_mailbox(),Some(None));
        row.predicted_centers=vec![Some(1),Some(1)];
        assert_eq!(row.terminal_mailbox(),Some(Some(1)));
        row.predicted_centers.push(Some(0));
        assert_eq!(row.terminal_mailbox(),Some(None));
        row.predicted_centers=vec![Some(1),None];
        assert_eq!(row.terminal_mailbox(),Some(None));
        row.decision=NativeBulletDecision::Deferred;
        assert_eq!(row.terminal_mailbox(),Some(None));
        row.decision=NativeBulletDecision::Waiting;
        assert_eq!(row.terminal_mailbox(),None);
        let owner=|rx:u16,ry:u16|(rx<32&&ry<32).then_some(u16::from(rx>=16));
        assert_eq!(projectile_owner(ProjectileCoord::new(16*256,0,0),&owner),Some(1));
        assert_eq!(projectile_owner(ProjectileCoord::new(-257,0,0),&owner),None);
        assert_eq!(projectile_owner(ProjectileCoord::new(-1,0,0),&owner),Some(0),
            "native signed lepton truncation, not floor division");
    }

    #[test]
    fn native_region_combat_receiver_scope_counts_only_completed_observations() {
        use NativeRegionCombatEvent::*;
        let target=NativeDamageTarget::Entity(17);
        let route=NativeReceiverRoute{
            target,attacker:Some(4),attacker_owner:Some(0),receiver_owner:Some(1),
            warhead:InternedId::from_index(1),requested_damage:25,health_before:Some(100),
        };
        let head=ReceiverBegin(route.clone());
        let tail=ReceiverEnd{target,returned_damage:25,health_after:Some(75)};
        let events=vec![head.clone(),tail.clone()];
        let report=NativeRegionCombatReceipt::from_events(events,2,0).unwrap();
        assert_eq!(report.cross_region_receivers,1);
        assert!(NativeRegionCombatReceipt::from_events(vec![head.clone()],2,0).is_err());
        assert!(NativeRegionCombatReceipt::from_events(vec![head.clone(),ReceiverEnd{
            target:NativeDamageTarget::Entity(3),returned_damage:25,health_after:None}],2,0).is_err());
        assert!(NativeRegionCombatReceipt::from_events(vec![head,tail.clone(),tail],2,0).is_err());
    }
}
