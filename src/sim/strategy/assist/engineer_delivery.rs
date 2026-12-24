//! Observational lineage of target-specific engineer purchases. The existing
//! EngineerLedger, Tracker, ControlBoard, factory and shuttle remain the
//! sole behavioral owners. No reading of this observer may authorize work.
use std::collections::{BTreeMap, BTreeSet};

use crate::sim::{
    command::Command,
    command_feedback::{Admission, Attempt, Execution, ExecutionStatus},
    control::{intent::AdmissionStatus, observation::Observation},
    intern::InternedId,
    production::ProductionCategory,
};
use super::{census::Census, tasks::{JobKind, TaskLedger}};

const RECEIPT_WINDOW: u64 = 450;

#[derive(Clone, Copy, Debug)]
struct Proposal {
    house: InternedId,
    at: u64,
    type_id: InternedId,
    target: u64,
    preparation: bool,
    capital: bool,
}
impl Proposal {
    fn emit(self, tick: u64, event: &str, attempt: Option<Attempt>,
        product: Option<u64>, task: Option<(u64,u64)>, reason: &str)
    {
        log::info!("auto play: skylyn_engineer_delivery tick={tick} house={} proposal={} type={} target={} mode={} capital={} event={event} attempt={:?} product={product:?} task={:?} task_target={:?} reason={reason}",
            self.house.index(), self.at, self.type_id.index(), self.target,
            if self.preparation {"prepare"} else {"capture"}, self.capital,
            attempt.map(|a|a.id.0), task.map(|t|t.0), task.map(|t|t.1));
    }
}

#[derive(Debug)]
struct Pending {
    proposal: Proposal,
    attempt: Option<Attempt>,
}
#[derive(Debug)]
struct Bound {
    proposal: Proposal,
    attempt: Attempt,
    delivered: bool,
    owned: bool,
    seen_tasks: BTreeSet<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Observer {
    house: Option<InternedId>,
    // Exact decision identity before host admission, never a native task ID.
    pending: BTreeMap<(u64,InternedId),Pending>,
    // Exact native product identities only. No type/position guesses.
    bound: BTreeMap<u64,Bound>,
    seen_products: BTreeSet<u64>,
}

pub(super) fn delivery_ready(census: &Census, actor: u64, ty: InternedId,
    line_holder: Option<u64>, aboard: bool) -> bool
{
    line_holder != Some(actor) && !aboard
        && !census.factory_handoffs.contains_key(&actor)
        && census.unit(actor).is_some_and(|u|
            u.type_id == ty && u.traits.engineer && u.controllable())
}

impl Observer {
    fn begin(&mut self, house: InternedId, now: u64) {
        if self.house == Some(house) { return; }
        self.pending.clear();
        self.bound.clear();
        self.seen_products.clear();
        self.house=Some(house);
        log::info!("auto play: skylyn_engineer_delivery_metrics tick={now} house={} schema=1",house.index());
    }

    pub(super) fn propose(&mut self, house: InternedId, now: u64, type_id: InternedId,
        target: u64, preparation: bool, capital: bool)
    {
        self.begin(house,now);
        let proposal=Proposal{house,at:now,type_id,target,preparation,capital};
        if let std::collections::btree_map::Entry::Vacant(slot)=self.pending.entry((now,type_id)) {
            slot.insert(Pending{proposal,attempt:None});
            proposal.emit(now,"proposed",None,None,None,"none");
        }
    }

    /// A typed rejection/defer is not an admitted native attempt.
    pub(super) fn intent_receipt(&mut self, now: u64, type_id: InternedId, status: AdmissionStatus) {
        let reason=match status {
            AdmissionStatus::Queued => return,
            AdmissionStatus::Deferred(_) => "admission_deferred",
            AdmissionStatus::Refused(_) => "admission_refused",
            AdmissionStatus::SuppressedByGroup => "admission_suppressed",
        };
        let key=(now,type_id);
        if self.pending.get(&key).is_some_and(|p|p.attempt.is_none()) {
            if let Some(p)=self.pending.remove(&key) {
                p.proposal.emit(now,"closed",None,None,None,reason);
            }
        }
    }

    pub(super) fn admitted(&mut self, receipt: &Admission) {
        let Command::QueueProduction{type_id}=receipt.command else {return;};
        let a=receipt.attempt;
        let Some(p)=self.pending.get_mut(&(a.issued_at,type_id)) else {return;};
        if p.proposal.house != a.owner || p.attempt.is_some() {return;}
        p.attempt=Some(a);
        p.proposal.emit(a.issued_at,"admitted",Some(a),None,None,"none");
    }

    pub(super) fn executed(&mut self, receipt: &Execution) {
        let Command::QueueProduction{type_id}=receipt.command else {return;};
        let key=(receipt.attempt.issued_at,type_id);
        if !self.pending.get(&key).is_some_and(|p|p.attempt==Some(receipt.attempt)) {
            return;
        }
        let Some(p)=self.pending.remove(&key) else {return;};
        let a=receipt.attempt;
        if let Some(actor)=receipt.dispatch_observation().applied_product() {
            if self.seen_products.insert(actor) {
                self.bound.insert(actor,Bound{proposal:p.proposal,attempt:a,delivered:false,
                    owned:false,seen_tasks:BTreeSet::new()});
                p.proposal.emit(receipt.tick,"bound",Some(a),Some(actor),None,"none");
            } else {
                // A conflicting product is not a second real engineer.
                p.proposal.emit(receipt.tick,"closed",Some(a),None,None,"duplicate_product");
            }
        } else {
            let reason=if receipt.status==ExecutionStatus::Refused {"dispatch_refused"}
                else {"applied_unbound"};
            p.proposal.emit(receipt.tick,"closed",Some(a),None,None,reason);
        }
    }

    pub(super) fn release_actor(&mut self, actor: u64, now: u64) {
        if let Some(b)=self.bound.remove(&actor) {
            b.proposal.emit(now,"closed",Some(b.attempt),Some(actor),None,"actor_scope");
        }
    }

    pub(super) fn scope_changed(&mut self, now: u64, production: bool, forces: bool) {
        if production && forces {return;}
        for (_,p) in std::mem::take(&mut self.pending) {
            p.proposal.emit(now,"closed",p.attempt,None,None,"domain_scope");
        }
        for (actor,b) in std::mem::take(&mut self.bound) {
            b.proposal.emit(now,"closed",Some(b.attempt),Some(actor),None,"domain_scope");
        }
    }

    /// Read legal own property and the already reconciled task ledger.
    /// A line holder, transported unit, native factory link or player-owned
    /// control is not a newly delivered engineer. Absence is not death proof.
    pub(super) fn observe(&mut self, obs: &Observation<'_>, census: &Census, tasks: &TaskLedger) {
        let now=obs.tick();
        self.begin(obs.house(),now);
        if !obs.production_enabled() || !obs.forces_enabled() {
            self.scope_changed(now,obs.production_enabled(),obs.forces_enabled());
            return;
        }
        self.pending.retain(|_,p|{
            if now.saturating_sub(p.proposal.at)<RECEIPT_WINDOW {return true;}
            p.proposal.emit(now,"closed",p.attempt,None,None,"receipt_unobserved");
            false
        });
        if self.bound.is_empty() {return;}
        let holder=obs.factory_line(ProductionCategory::Infantry).and_then(|f|f.product_entity);
        self.bound.retain(|&actor,b|{
            let p=b.proposal;
            // World objective and engineer attribution are independent.
            if !b.owned && obs.owns_object(p.target) && obs.health(p.target).is_some_and(|hp|hp>0) {
                b.owned=true;
                p.emit(now,"target_owned",Some(b.attempt),Some(actor),None,"none");
            }
            if holder!=Some(actor) && !obs.owns_object(actor) {
                p.emit(now,"closed",Some(b.attempt),Some(actor),None,"actor_unavailable");
                return false;
            }
            if obs.owns_object(actor) && obs.owned_by_hand(actor) {
                p.emit(now,"closed",Some(b.attempt),Some(actor),None,"actor_scope");
                return false;
            }
            if !b.delivered && delivery_ready(census,actor,p.type_id,holder,
                obs.inside_transport(actor).is_some())
            {
                b.delivered=true;
                p.emit(now,"delivered",Some(b.attempt),Some(actor),None,"none");
            }
            if b.delivered {
                if let Some(job)=tasks.get(actor).filter(|j|j.kind==JobKind::Engineer) {
                    if let Some(target)=job.target {
                        if b.seen_tasks.insert(job.id.0) {
                            p.emit(now,"task_observed",Some(b.attempt),Some(actor),
                                Some((job.id.0,target)),"none");
                        }
                    }
                }
            }
            true
        });
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::{command_feedback::AttemptId, intern::StringInterner};

    #[test]
    fn capital_engineer_delivery_requires_exact_admission_and_dispatch() {
        let mut strings=StringInterner::default();
        let house=strings.intern("Americans");
        let foreign=strings.intern("Russians");
        let ty=strings.intern("ENG");
        let other=strings.intern("OTHER");
        let mut observer=Observer::default();
        observer.propose(house,10,ty,71,true,true);
        let a=Attempt{id:AttemptId(3),owner:house,issued_at:10,authority:1};
        let command=Command::QueueProduction{type_id:ty};
        observer.admitted(&Admission{attempt:Attempt{owner:foreign,..a},command:command.clone()});
        assert!(observer.pending[&(10,ty)].attempt.is_none());
        observer.admitted(&Admission{attempt:a,command:Command::QueueProduction{type_id:other}});
        assert!(observer.pending[&(10,ty)].attempt.is_none());
        observer.admitted(&Admission{attempt:a,command:command.clone()});
        let receipt=Execution{attempt:a,tick:11,command:command.clone(),
            status:ExecutionStatus::Applied,product:Some(42)};
        observer.executed(&Execution{attempt:Attempt{id:AttemptId(4),..a},..receipt.clone()});
        assert!(observer.bound.is_empty());
        observer.executed(&receipt);
        assert_eq!(observer.bound[&42].proposal.target,71);
        assert!(!observer.bound[&42].delivered);
        observer.executed(&receipt);
        assert_eq!(observer.bound.len(),1);
        observer.release_actor(42,12);
        assert!(observer.bound.is_empty());
    }

    #[test]
    fn capital_engineer_delivery_refusal_unknown_and_scope_do_not_bind() {
        let mut strings=StringInterner::default();
        let house=strings.intern("Americans");
        let ty=strings.intern("ENG");
        let mut observer=Observer::default();
        for (at,status,product) in [(10,ExecutionStatus::Refused,Some(43)),
            (20,ExecutionStatus::Applied,None)] {
            observer.propose(house,at,ty,71,true,true);
            let attempt=Attempt{id:AttemptId(at),owner:house,issued_at:at,authority:1};
            let command=Command::QueueProduction{type_id:ty};
            observer.admitted(&Admission{attempt,command:command.clone()});
            observer.executed(&Execution{attempt,tick:at+1,command,status,product});
        }
        assert!(observer.bound.is_empty() && observer.pending.is_empty());
        observer.propose(house,30,ty,71,true,true);
        observer.intent_receipt(30,ty,AdmissionStatus::Deferred(
            crate::sim::control::intent::AdmissionDelay::Cooldown));
        assert!(observer.pending.is_empty());
        observer.propose(house,40,ty,71,true,true);
        let attempt=Attempt{id:AttemptId(40),owner:house,issued_at:40,authority:1};
        let command=Command::QueueProduction{type_id:ty};
        observer.admitted(&Admission{attempt,command:command.clone()});
        observer.scope_changed(40,true,false);
        observer.executed(&Execution{attempt,tick:41,command,status:ExecutionStatus::Applied,product:Some(47)});
        assert!(observer.bound.is_empty() && observer.pending.is_empty());
    }

    #[test]
    fn capital_engineer_delivery_observation_requires_release_and_matching_actor() {
        let rules=crate::rules::ruleset::RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=ENG\n[BuildingTypes]\n0=OIL\n\
             [ENG]\nStrength=100\nSpeed=5\nEngineer=yes\nArmor=none\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [OIL]\nStrength=500\nFoundation=1x1\nCapturable=yes\nProduceCashAmount=20\n",
        )).expect("engineer delivery fixture");
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xCA76);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let actor=sim.spawn_object("ENG","Americans",8,20,255,&rules).unwrap();
        let other=sim.spawn_object("ENG","Americans",10,20,255,&rules).unwrap();
        let target=sim.spawn_object("OIL","Russians",22,20,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut brain=super::super::AssistBrain::new(0xCA76);
        brain.rebuild_census(&rules,&obs);
        let ty=brain.census.unit(actor).unwrap().type_id;
        assert!(delivery_ready(&brain.census,actor,ty,None,false));
        assert!(!delivery_ready(&brain.census,actor,ty,Some(actor),false));
        assert!(!delivery_ready(&brain.census,actor,ty,None,true));
        brain.census.factory_handoffs.insert(actor,99);
        assert!(!delivery_ready(&brain.census,actor,ty,None,false));
        brain.census.factory_handoffs.remove(&actor);

        // Synthetic native binding; the census and task ledger are real
        // host fixture observations, not proof of a real production run.
        let mut trace=Observer::default();
        let now=obs.tick();
        trace.propose(owner,now,ty,target,false,false);
        let attempt=Attempt{id:AttemptId(1),owner,issued_at:now,authority:1};
        let command=Command::QueueProduction{type_id:ty};
        trace.admitted(&Admission{attempt,command:command.clone()});
        trace.executed(&Execution{attempt,tick:now,command,
            status:ExecutionStatus::Applied,product:Some(actor)});
        brain.tracked.tasks.claim(now,other,JobKind::Engineer,Some(target),Some((22,20)),(10,20));
        trace.observe(&obs,&brain.census,&brain.tracked.tasks);
        assert!(trace.bound[&actor].delivered);
        assert!(trace.bound[&actor].seen_tasks.is_empty());
        brain.tracked.tasks.claim(now,actor,JobKind::Engineer,Some(target),Some((22,20)),(8,20));
        trace.observe(&obs,&brain.census,&brain.tracked.tasks);
        trace.observe(&obs,&brain.census,&brain.tracked.tasks);
        assert_eq!(trace.bound[&actor].seen_tasks.len(),1);
        let held=BTreeSet::from([actor]);
        let manual=Observation::new(&sim,owner).with_manual_scope(&held);
        trace.observe(&manual,&brain.census,&brain.tracked.tasks);
        assert!(trace.bound.is_empty());
    }

}
