// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Group ownership transaction. All operations run under the one Directory
//! owner. Preflight the entire group before any record is mutated: no cloning
//! the global directory, and no partial publication of cargo/transport.
use super::*;

#[derive(Debug)]
pub struct GroupTicket {
    group: u64,
    members: Vec<Transaction>,
}
impl GroupTicket {
    pub fn members(&self) -> &[Transaction] { &self.members }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupStage {
    pub tx: Transaction,
    pub destination: NativeKey,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupRollback {
    pub tx: Transaction,
    pub discarded: Option<NativeKey>,
    pub restored: NativeKey,
}

impl Directory {
    pub(crate) fn reference_source_house(&self, route: Route) -> Option<&str> {
        self.bindings.house(route.native.region, route.player)
    }
    /// Route and fence every member at the same boundary. Native support,
    /// completeness of the relationship graph, and placement remain external
    /// preflight requirements. This is not an implicit group discovery API.
    pub fn begin_group(&mut self, routes: &[Route], destination: usize) -> Result<GroupTicket, Error> {
        if routes.is_empty() { return Err(Error::Conflict); }
        let mut unique = BTreeSet::new();
        let source = routes[0].native.region;
        for route in routes {
            if !unique.insert(route.id) || route.native.region != source {
                return Err(Error::Conflict);
            }
            if self.route(route.player, route.id, route.epoch)? != *route {
                return Err(Error::Conflict);
            }
            if !self.bindings.layout.permits_transfer(source,destination) {
                return Err(Error::WrongRegion);
            }
            if self.bindings.house(destination, route.player).is_none() {
                return Err(Error::MissingBinding);
            }
            route.epoch.checked_add(1).ok_or(Error::Exhausted)?;
        }
        let end = self.next_tx.checked_add(u64::try_from(routes.len()).map_err(|_| Error::Exhausted)?)
            .ok_or(Error::Exhausted)?;
        let group = self.next_tx + 1;
        let members: Vec<_> = routes.iter().enumerate().map(|(i, route)| Transaction {
            id: route.id, sequence: group + i as u64, epoch: route.epoch,
            from: route.native, destination,
        }).collect();
        for &tx in &members {
            self.actors.get_mut(&tx.id).expect("preflighted actor").pending =
                Some(Pending { tx, phase: Phase::Preparing, group: Some(group) });
        }
        self.next_tx = end;
        Ok(GroupTicket { group, members })
    }

    fn group_pending(&self, group: &GroupTicket) -> Result<Vec<Pending>, Error> {
        group.members.iter().map(|&tx| {
            let pending = self.record(tx.id)?.pending.ok_or(Error::WrongTransaction)?;
            if pending.group != Some(group.group) || pending.tx != tx {
                return Err(Error::WrongTransaction);
            }
            Ok(pending)
        }).collect()
    }

    fn set_group_phase(&mut self, group: &GroupTicket, tx: Transaction, phase: Phase) {
        self.actors.get_mut(&tx.id).expect("preflighted group member").pending =
            Some(Pending { tx, phase, group: Some(group.group) });
    }

    /// Entire receipt vector must match the ticket order. No collision with
    /// any occupied/reserved native ID, including another group member.
    pub fn stage_group(&mut self, group: &GroupTicket, receipts: &[GroupStage]) -> Result<(), Error> {
        let pending = self.group_pending(group)?;
        if receipts.len() != pending.len() { return Err(Error::Conflict); }
        let mut keys = BTreeSet::new();
        for (p, r) in pending.iter().zip(receipts) {
            if p.tx != r.tx || p.phase != Phase::Preparing { return Err(Error::WrongPhase); }
            if r.destination.local_id == 0 || r.destination.region != p.tx.destination {
                return Err(Error::WrongRegion);
            }
            self.validate_destination_id(p.tx,r.destination)?;
            if !keys.insert(r.destination) || self.native.contains_key(&r.destination) {
                return Err(Error::Conflict);
            }
        }
        for r in receipts {
            self.set_group_phase(group, r.tx, Phase::Staged(r.destination));
            self.native.insert(r.destination, r.tx.id);
        }
        Ok(())
    }

    pub fn request_group_activation(&mut self, group: &GroupTicket) -> Result<(), Error> {
        let pending = self.group_pending(group)?;
        if pending.iter().any(|p| !matches!(p.phase, Phase::Staged(_))) {
            return Err(Error::WrongPhase);
        }
        for p in pending {
            let Phase::Staged(dest) = p.phase else { unreachable!("preflight"); };
            self.set_group_phase(group, p.tx, Phase::ActivationRequested(dest));
        }
        Ok(())
    }

    pub fn activate_group(&mut self, group: &GroupTicket, receipts: &[GroupStage]) -> Result<(), Error> {
        let pending = self.group_pending(group)?;
        if receipts.len() != pending.len() { return Err(Error::Conflict); }
        for (p, r) in pending.iter().zip(receipts) {
            if p.tx != r.tx || p.phase != Phase::ActivationRequested(r.destination) {
                return Err(Error::WrongPhase);
            }
        }
        for r in receipts { self.set_group_phase(group, r.tx, Phase::Activated(r.destination)); }
        Ok(())
    }

    /// Caller must provide exact native source retirement keys for all members.
    /// After activation, absence of any receipt leaves the ENTIRE group fenced.
    pub fn finalize_group(&mut self, group: &GroupTicket, receipts: &[GroupStage],
        retired: &[NativeKey]) -> Result<Vec<Route>, Error>
    {
        let pending = self.group_pending(group)?;
        if receipts.len() != pending.len() || retired.len() != pending.len() {
            return Err(Error::Conflict);
        }
        for ((p, r), &source) in pending.iter().zip(receipts).zip(retired) {
            if p.tx != r.tx || p.phase != Phase::Activated(r.destination)
                || source != p.tx.from || self.native.get(&source) != Some(&p.tx.id)
                || self.native.get(&r.destination) != Some(&p.tx.id)
            { return Err(Error::Conflict); }
            self.record(p.tx.id)?.route.epoch.checked_add(1).ok_or(Error::Exhausted)?;
        }
        let mut result = Vec::with_capacity(receipts.len());
        for r in receipts {
            let actor = self.actors.get_mut(&r.tx.id).expect("preflighted actor");
            actor.route.native = r.destination;
            actor.route.epoch += 1;
            actor.pending = None;
            self.native.remove(&r.tx.from);
            result.push(actor.route);
        }
        Ok(result)
    }

    /// Explicit native proof of no activation, discard, and restoration of
    /// each exact source. Timeout/disconnect and post-activation rollback are
    /// not proof. Old epochs are invalidated as in single-object rollback.
    pub fn rollback_group(&mut self, group: &GroupTicket, receipts: &[GroupRollback])
        -> Result<Vec<Route>, Error>
    {
        let pending = self.group_pending(group)?;
        if receipts.len() != pending.len() { return Err(Error::Conflict); }
        for (p, r) in pending.iter().zip(receipts) {
            let dest = match p.phase {
                Phase::Preparing => None,
                Phase::Staged(dest) | Phase::ActivationRequested(dest) => Some(dest),
                Phase::Activated(_) => return Err(Error::WrongPhase),
            };
            if r.tx != p.tx || r.restored != p.tx.from || r.discarded != dest
                || self.native.get(&r.restored) != Some(&p.tx.id)
                || dest.is_some_and(|d| self.native.get(&d) != Some(&p.tx.id))
            { return Err(Error::Conflict); }
            self.record(p.tx.id)?.route.epoch.checked_add(1).ok_or(Error::Exhausted)?;
        }
        let mut result = Vec::with_capacity(receipts.len());
        for r in receipts {
            let actor = self.actors.get_mut(&r.tx.id).expect("preflighted actor");
            actor.route.epoch += 1;
            actor.pending = None;
            if let Some(dest) = r.discarded { self.native.remove(&dest); }
            result.push(actor.route);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Directory, Route, Route) {
        let mut d = super::super::fixture(true).unwrap();
        let a = d.register(0, NativeKey { region: 0, local_id: 7 }).unwrap();
        let b = d.register(0, NativeKey { region: 0, local_id: 8 }).unwrap();
        (d, a, b)
    }
    fn stages(g: &GroupTicket) -> Vec<GroupStage> {
        g.members().iter().enumerate().map(|(i, &tx)| GroupStage {
            tx, destination: NativeKey { region: 1, local_id: 9 + i as u64 }
        }).collect()
    }
    #[test]
    fn native_reference_resolution_never_guesses_target_region() {
        use crate::residency_contract::resolve_entity_references;
        use vera20k_core::sim::world::native_residency::{NativeReference, ResidencyRow};
        let (d,a,b)=setup();
        let mut row=ResidencyRow { id:a.native.local_id, house:"Local".into(),
            type_name:"test".into(), category:"Unit".into(), miner:false,bomb:false,spawn:false,
            slave:false,capture:false,cloak:false,reaches_all_expiries:false,
            references:vec![NativeReference{role:"native_expiry",slot:0,
                target:b.native.local_id,target_kind:Some("Entity".into())}] };
        assert_eq!(resolve_entity_references(&d,a,&row).unwrap()[0].target,b.id);
        row.references[0].target_kind=Some("Projectile".into());
        assert!(resolve_entity_references(&d,a,&row).is_err());
        row.references[0].target_kind=Some("Entity".into());
        row.references[0].target=999;
        assert!(resolve_entity_references(&d,a,&row).is_err());
    }
    #[test]
    fn invalid_member_does_not_fence_first() {
        let (mut d, a, mut b) = setup();
        b.epoch += 1;
        assert_eq!(d.begin_group(&[a,b],1).unwrap_err(), Error::WrongEpoch);
        assert_eq!(d.route(a.player,a.id,a.epoch),Ok(a));
    }
    #[test]
    fn group_fence_stage_and_commit_are_atomic() {
        let (mut d,a,b)=setup();
        let g=d.begin_group(&[a,b],1).unwrap();
        let good=stages(&g);
        let mut bad=good.clone();
        bad[1].destination=bad[0].destination;
        assert_eq!(d.stage_group(&g,&bad),Err(Error::Conflict));
        assert_eq!(d.staged(g.members()[0],good[0].destination),Err(Error::WrongTransaction));
        d.stage_group(&g,&good).unwrap();
        d.request_group_activation(&g).unwrap();
        assert_eq!(d.activate_group(&g,&good[..1]),Err(Error::Conflict));
        d.activate_group(&g,&good).unwrap();
        assert_eq!(d.finalize_group(&g,&good,&[a.native]),Err(Error::Conflict));
        assert_eq!(d.current(a.id),Err(Error::Busy));
        assert_eq!(d.current(b.id),Err(Error::Busy));
        let r=d.finalize_group(&g,&good,&[a.native,b.native]).unwrap();
        assert_eq!(r[0].id,a.id); assert_eq!(r[1].id,b.id);
        assert_eq!(r[0].epoch,a.epoch+1); assert_eq!(r[1].native,good[1].destination);
    }
    #[test]
    fn rollback_requires_all_exact_negative_receipts() {
        let (mut d,a,b)=setup();
        let g=d.begin_group(&[a,b],1).unwrap();
        let staged=stages(&g);
        d.stage_group(&g,&staged).unwrap();
        d.request_group_activation(&g).unwrap();
        let receipts=staged.iter().map(|r|GroupRollback{tx:r.tx,discarded:Some(r.destination),
            restored:r.tx.from}).collect::<Vec<_>>();
        assert_eq!(d.rollback_group(&g,&receipts[..1]),Err(Error::Conflict));
        assert_eq!(d.current(a.id),Err(Error::Busy));
        let restored=d.rollback_group(&g,&receipts).unwrap();
        assert_eq!(restored[0].native,a.native); assert_eq!(restored[1].epoch,b.epoch+1);
        assert_eq!(d.by_native(staged[0].destination),Ok(None));
    }
    #[test]
    fn after_activation_no_rollback() {
        let (mut d,a,b)=setup();
        let g=d.begin_group(&[a,b],1).unwrap();
        let staged=stages(&g);
        d.stage_group(&g,&staged).unwrap(); d.request_group_activation(&g).unwrap();
        d.activate_group(&g,&staged).unwrap();
        let receipts=staged.iter().map(|r|GroupRollback{tx:r.tx,discarded:Some(r.destination),
            restored:r.tx.from}).collect::<Vec<_>>();
        assert_eq!(d.rollback_group(&g,&receipts),Err(Error::WrongPhase));
        assert_eq!(d.current(a.id),Err(Error::Busy));
    }
}
