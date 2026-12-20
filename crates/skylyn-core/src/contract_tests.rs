use std::collections::BTreeSet;

use crate::{
    autonomy::*,
    budget::Budget,
    contracts::{DemandRef, EndReason, TaskId, TaskIds},
    demand::*,
    history::History,
    task_record::{Origin, TaskEvent, TaskRecord},
};

fn requirement(slot: u32, threshold: u32, production: bool) -> Requirement<u32> {
    Requirement { slot, key: 10, threshold, deadline: Some(100),
        purpose: Purpose::StrategicReserve,
        production: production.then_some(PurchaseAllowance { quantity: 10, total_cost: 10_000 }) }
}
fn wallet() -> Budget { Budget { committed: 0, free: 5_000, income: Some(100_000) } }

#[test]
fn ap029_no_implicit_strategic_reserve_or_player_scope() {
    let mut l1 = Mandates::new(16);
    let mut l2 = DemandBook::new(16);
    let decision = l1.publish(1, DecisionCause::StrategicChoice, &[requirement(0, 3, false)]).unwrap();
    let d = DemandRef { decision, slot: 0 };
    let mut cash = wallet();
    let none = BTreeSet::new();
    assert_eq!(l2.propose_purchase(2, &l1, d, &none, 10, 1000, true, &mut cash), Err(Error::Unauthorized));
    let new = l1.revise(3, decision, DecisionCause::PlayerIntent, &[requirement(0, 3, true)]).unwrap();
    assert_eq!(l2.propose_purchase(3, &l1, d, &none, 10, 1000, true, &mut cash), Err(Error::Unauthorized));
    let d = DemandRef { decision: new, slot: 0 };
    assert_eq!(l2.propose_purchase(3, &l1, d, &none, 10, 1000, false, &mut cash), Err(Error::Unauthorized));
    assert_eq!(cash, wallet());
    assert!(l2.outstanding().next().is_none());
    assert_eq!(l2.propose_purchase(100, &l1, d, &none, 10, 1000, true, &mut cash), Err(Error::Unauthorized));
}

#[test]
fn ap029_stock_is_exclusive_and_old_release_cannot_drop_new_lease() {
    let mut l1 = Mandates::new(16);
    let mut l2 = DemandBook::new(16);
    let decision = l1.publish(1, DecisionCause::StrategicChoice,
        &[requirement(0, 3, false), requirement(1, 3, false)]).unwrap();
    let a = DemandRef { decision, slot: 0 };
    let b = DemandRef { decision, slot: 1 };
    let old = l2.reserve_stock(2, &l1, a, 71, 10, true).unwrap();
    assert_eq!(l2.reserve_stock(2, &l1, a, 71, 10, true), Ok(old));
    assert_eq!(l2.reserve_stock(2, &l1, b, 71, 10, true), Err(Error::AlreadyReserved));
    assert_eq!(l2.reserve_stock(2, &l1, b, 72, 99, true), Err(Error::WrongProduct));
    assert_eq!(l2.reserve_stock(2, &l1, b, 72, 10, false), Err(Error::Unauthorized));
    assert_eq!(l2.progress(2, &l1, a, &BTreeSet::from([71,72])).unwrap().usable, 1);
    assert_eq!(l2.progress(2, &l1, a, &BTreeSet::new()).unwrap().usable, 0);
    assert!(l2.release_stock(3, old, StockRelease::NoLongerUsable));
    let new = l2.reserve_stock(4, &l1, a, 71, 10, true).unwrap();
    assert_ne!(old, new);
    assert!(!l2.release_stock(4, old, StockRelease::ScopeReleased));
    assert_eq!(l2.stock_lease(71), Some(new));
    l1.revoke(5, decision, DecisionCause::AuthorizationChanged).unwrap();
    l2.reconcile_mandates(5, &l1);
    assert_eq!(l2.stock_owner(71), None);
    assert!(matches!(l2.history().entries().last().unwrap().event,
        Event::StockReleased { reason: StockRelease::MandateEnded, .. }));
}

#[test]
fn ap029_in_flight_supply_is_not_actual_and_receipts_are_exact() {
    let mut l1 = Mandates::new(32);
    let mut l2 = DemandBook::new(32);
    let decision = l1.publish(1, DecisionCause::StrategicChoice, &[requirement(0, 3, true)]).unwrap();
    let d = DemandRef { decision, slot: 0 };
    l2.reserve_stock(2,&l1,d,71,10,true).unwrap();
    let usable = BTreeSet::from([71]);
    let mut cash = wallet();
    assert_eq!(l2.propose_purchase(2,&l1,d,&BTreeSet::from([71,73]),10,800,true,&mut cash),Err(Error::UnallocatedSupply));
    let p = l2.propose_purchase(2,&l1,d,&usable,10,800,true,&mut cash).unwrap();
    let q = l2.propose_purchase(2,&l1,d,&usable,10,800,true,&mut cash).unwrap();
    let progress = l2.progress(2,&l1,d,&usable).unwrap();
    assert_eq!((progress.actual_gap(),progress.procurement_gap(),progress.pending),(2,0,2));
    assert_eq!(l2.propose_purchase(2,&l1,d,&usable,10,800,true,&mut cash),Err(Error::NotNeeded));
    assert_eq!((cash.free,cash.committed),(3400,1600));
    let a = Attempt{id:1,issued_at:2};
    let b = Attempt{id:2,issued_at:2};
    assert_eq!(l2.executed(2,p,a),Err(Error::WrongReceipt));
    l2.admit(2,p,a).unwrap();
    assert_eq!(l2.admit(2,q,a),Err(Error::WrongReceipt));
    l2.admit(2,q,b).unwrap();
    assert_eq!(l2.executed(3,p,b),Err(Error::WrongReceipt));
    l2.executed(3,q,b).unwrap(); // execution order need not match admission
    l2.executed(3,p,a).unwrap();
    assert_eq!(l2.finish(4,p,Some(b),PurchaseOutcome::Delivered(72)),Err(Error::WrongReceipt));
    l2.finish(4,p,Some(a),PurchaseOutcome::Delivered(72)).unwrap();
    assert_eq!(l2.progress(4,&l1,d,&BTreeSet::from([71,72])).unwrap().actual_gap(),2);
    l2.reserve_stock(4,&l1,d,72,10,true).unwrap();
    assert_eq!(l2.progress(4,&l1,d,&BTreeSet::from([71,72])).unwrap().actual_gap(),1);
    assert_eq!(l2.finish(5,p,Some(a),PurchaseOutcome::Delivered(72)),Err(Error::UnknownPurchase));
    l2.finish(5,q,Some(b),PurchaseOutcome::Unconfirmed).unwrap();
    assert_eq!(l2.progress(5,&l1,d,&BTreeSet::from([71,72])).unwrap().procurement_gap(),1);
}

#[test]
fn ap029_revision_keeps_obligations_and_explicit_transfers_keep_origin() {
    let mut l1 = Mandates::new(16);
    let mut l2 = DemandBook::new(32);
    let a = l1.publish(1,DecisionCause::StrategicChoice,&[requirement(0,1,true)]).unwrap();
    let d = DemandRef{decision:a,slot:0};
    let none = BTreeSet::new();
    let mut cash = wallet();
    let p = l2.propose_purchase(2,&l1,d,&none,10,900,true,&mut cash).unwrap();
    let attempt = Attempt{id:4,issued_at:2};
    l2.admit(2,p,attempt).unwrap();
    l2.executed(3,p,attempt).unwrap();
    let b = l1.revise(4,a,DecisionCause::ChangedEvidence,&[requirement(0,1,false)]).unwrap();
    let new = DemandRef{decision:b,slot:0};
    l2.reconcile_mandates(4,&l1);
    assert_eq!(l2.progress(4,&l1,d,&none),Err(Error::Unauthorized));
    assert_eq!(l2.purchase(p).unwrap().origin,d);
    assert_eq!(l2.transfer(4,&l1,p,new,&none,false),Err(Error::Unauthorized));
    l2.transfer(4,&l1,p,new,&none,true).unwrap();
    assert_eq!(l2.purchase(p).unwrap().beneficiary,new);
    assert_eq!(l2.progress(4,&l1,new,&none).unwrap().pending,1);
    l1.revoke(5,b,DecisionCause::AuthorizationChanged).unwrap();
    assert_eq!(l1.revise(6,b,DecisionCause::StrategicChoice,&[requirement(0,1,true)]),Err(Error::StaleDecision));
    let ended = l2.finish(6,p,Some(attempt),PurchaseOutcome::Delivered(99)).unwrap();
    assert_eq!((ended.origin,ended.beneficiary),(d,new));
    assert_eq!(l2.reserve_stock(6,&l1,new,99,10,true),Err(Error::Unauthorized));
    assert_eq!(l2.stock_owner(99),None);
    assert!(l2.outstanding().next().is_none());
    assert_eq!(cash.free,4100);
}

#[test]
fn ap029_allowance_is_distinct_from_native_cash_and_never_implicitly_renews() {
    let mut l1 = Mandates::new(16);
    let mut l2 = DemandBook::new(16);
    let mut r = requirement(0,3,true);
    r.production = Some(PurchaseAllowance{quantity:2,total_cost:1100});
    let d = DemandRef{decision:l1.publish(1,DecisionCause::StrategicChoice,&[r]).unwrap(),slot:0};
    let none = BTreeSet::new();
    let mut small = Budget{free:300,..wallet()};
    assert_eq!(l2.propose_purchase(2,&l1,d,&none,10,800,true,&mut small),Err(Error::NoFunds));
    let mut cash = wallet();
    let p = l2.propose_purchase(2,&l1,d,&none,10,800,true,&mut cash).unwrap();
    l2.finish(2,p,None,PurchaseOutcome::ProposalRefused).unwrap();
    assert_eq!(l2.progress(2,&l1,d,&none).unwrap().procurement_gap(),3);
    assert_eq!(l2.propose_purchase(3,&l1,d,&none,10,400,true,&mut cash),Err(Error::AllowanceExceeded));
    let q = l2.propose_purchase(3,&l1,d,&none,10,200,true,&mut cash).unwrap();
    let a = Attempt{id:5,issued_at:3};
    l2.admit(3,q,a).unwrap();
    l2.finish(4,q,Some(a),PurchaseOutcome::NativeRefused).unwrap();
    assert_eq!(l2.propose_purchase(4,&l1,d,&none,10,50,true,&mut cash),Err(Error::AllowanceExceeded));
}

#[test]
fn ap029_reciprocal_authorization_and_fallback_boundary() {
    let mut l1 = Mandates::new(16);
    let d = DemandRef{decision:l1.publish(1,DecisionCause::PlayerIntent,&[requirement(0,1,false)]).unwrap(),slot:0};
    let id = TaskId(1);
    let contract = TaskContract {
        id, actor:9, demand:d, objective:100, expires_at:Some(30),
        delegation: Delegation { actions:Choice::Fixed(1), methods:Choice::OneOf(BTreeSet::from([2,3])),
            local_goals:Choice::OneOf(BTreeSet::from([100,200])), resource_limit:5,risk_limit:Risk::Low },
        fallback:vec![Fallback{trigger:FallbackTrigger::Satisfied,local_goal:300},
                      Fallback{trigger:FallbackTrigger::Satisfied,local_goal:200}],
    };
    let step = Step{action:1,method:3,local_goal:100,extra_cost:3,risk:Risk::Low};
    assert_eq!(contract.check_step(2,id,Some(d),true,&step,2),Ok(()));
    assert_eq!(contract.check_step(2,id,Some(d),true,&step,3),Err(Denial::Resource));
    assert_eq!(contract.check_step(2,id,Some(d),true,&Step{method:9,..step},0),Err(Denial::Method));
    assert_eq!(contract.check_step(2,id,Some(d),true,&Step{action:9,..step},0),Err(Denial::Action));
    assert_eq!(contract.check_step(2,id,Some(d),true,&Step{local_goal:300,..step},0),Err(Denial::LocalGoal));
    assert_eq!(contract.check_step(2,id,Some(d),true,&Step{risk:Risk::High,..step},0),Err(Denial::Risk));
    assert_eq!(contract.check_step(2,TaskId(2),Some(d),true,&step,0),Err(Denial::WrongTask));
    assert_eq!(contract.check_step(2,id,None,true,&step,0),Err(Denial::StaleDemand));
    assert_eq!(contract.check_step(30,id,Some(d),true,&step,0),Err(Denial::Expired));
    assert_eq!(contract.check_step(2,id,Some(d),false,&step,0),Err(Denial::OutsideHostScope));
    assert_eq!(contract.continuation(3,EndReason::EffectObserved,true,Some(d),|_|true),Continuation::Candidate(&200));
    assert_eq!(contract.continuation(3,EndReason::EffectObserved,false,Some(d),|_|true),Continuation::RetireActor);
    assert_eq!(contract.continuation(3,EndReason::Unconfirmed,true,Some(d),|_|true),Continuation::ReportBlocked);
    assert_eq!(contract.continuation(3,EndReason::EffectObserved,true,None,|_|true),Continuation::DefaultDuty);
    assert_eq!(resolve_assistance(AssistanceBoundary::WithinDelegation,true),AssistanceResolution::Coordinate);
    assert_eq!(resolve_assistance(AssistanceBoundary::WithinDelegation,false),AssistanceResolution::DeferAndReport);
    assert_eq!(resolve_assistance(AssistanceBoundary::NeedStrategicChoice,true),AssistanceResolution::AskL1);
    assert_eq!(resolve_assistance(AssistanceBoundary::NeedPlayerAuthorization,true),AssistanceResolution::AskPlayer);
}

#[test]
fn ap029_history_retains_lineage_and_explicitly_reports_eviction() {
    let mut ids=TaskIds::default();
    let a=TaskRecord{id:ids.allocate().unwrap(),actor:7,origin:Origin::LegacyUnattributed,assigned_at:1,detail:30};
    let b=TaskRecord{id:ids.allocate().unwrap(),assigned_at:2,detail:40,..a};
    let c=TaskRecord{detail:41,..b};
    let mut h=History::new(2);
    h.record(1,TaskEvent::committed(None,Some(a),EndReason::Released).unwrap());
    h.record(2,TaskEvent::committed(Some(a),Some(b),EndReason::Superseded).unwrap());
    assert!(TaskEvent::committed(Some(b),Some(b),EndReason::Released).is_none());
    h.record(3,TaskEvent::committed(Some(b),Some(c),EndReason::Superseded).unwrap());
    h.record(4,TaskEvent::committed(Some(c),None,EndReason::TargetChanged).unwrap());
    assert_eq!((h.sequence(),h.discarded(),h.len()),(4,2,2));
    assert!(matches!(h.entries().next().unwrap().event,TaskEvent::Adjusted{previous,current}
        if previous.id==current.id && current.detail==41));
    assert!(matches!(h.entries().last().unwrap().event,TaskEvent::Retired{task,reason:EndReason::TargetChanged} if task.id==b.id));
}

#[test]
fn ap029_invalid_mandates_do_not_mutate_decision_register() {
    let mut l1 = Mandates::new(16);
    assert_eq!(l1.publish(1,DecisionCause::PlayerIntent,&[requirement(0,1,true),requirement(0,2,true)]),Err(Error::InvalidRequirement));
    assert_eq!(l1.publish(100,DecisionCause::PlayerIntent,&[requirement(0,1,true)]),Err(Error::InvalidRequirement));
    assert!(l1.history().is_empty());
    let d = l1.publish(1,DecisionCause::PlayerIntent,&[requirement(0,1,true)]).unwrap();
    assert_eq!(l1.revise(2,d,DecisionCause::ChangedEvidence,&[requirement(0,0,true)]),Err(Error::InvalidRequirement));
    assert!(l1.requirement(2,DemandRef{decision:d,slot:0}).is_some());
}

#[test]
fn ap073_stock_lineage_does_not_grant_old_authority() {
    let mut l1=Mandates::new(0); // lineage is not reconstructed from log history
    let mut l2=DemandBook::new(16);
    let a=DemandRef{decision:l1.publish(1,DecisionCause::StrategicChoice,&[requirement(0,3,false)]).unwrap(),slot:0};
    let old=l2.reserve_stock(2,&l1,a,71,10,true).unwrap();
    let b=DemandRef{decision:l1.revise(3,a.decision,DecisionCause::ChangedEvidence,&[requirement(0,5,true)]).unwrap(),slot:0};
    assert!(l1.stock_continues(3,a,b));
    assert!(l1.requirement(3,a).is_none());
    l2.reconcile_mandates(3,&l1);
    assert_eq!(l2.reserve_stock(3,&l1,a,71,10,true),Err(Error::Unauthorized));
    assert_eq!(l2.reserve_stock(3,&l1,b,71,10,false),Err(Error::Unauthorized));
    let fresh=l2.reserve_stock(3,&l1,b,71,10,true).unwrap();
    assert_ne!(fresh.id,old.id);
    assert!(!l2.release_stock(3,old,StockRelease::ScopeReleased));
    assert_eq!(l2.stock_lease(71),Some(fresh));
    let c=DemandRef{decision:l1.revise(4,b.decision,DecisionCause::AuthorizationChanged,&[requirement(0,5,false)]).unwrap(),slot:0};
    assert!(!l1.stock_continues(4,b,c));
    assert!(!l1.stock_continues(4,a,c));
    assert!(!l1.stock_continues(4,a,b));
}

#[test]
fn ap073_stock_lineage_requires_same_work_and_live_immediate_predecessor() {
    let mut l1=Mandates::new(16);
    let a=DemandRef{decision:l1.publish(1,DecisionCause::StrategicChoice,&[requirement(0,3,false)]).unwrap(),slot:0};
    let b=DemandRef{decision:l1.revise(2,a.decision,DecisionCause::ChangedEvidence,&[requirement(0,4,false)]).unwrap(),slot:0};
    let c=DemandRef{decision:l1.revise(3,b.decision,DecisionCause::ChangedEvidence,&[requirement(0,5,false)]).unwrap(),slot:0};
    assert!(l1.stock_continues(3,b,c));
    assert!(!l1.stock_continues(3,a,c));
    assert!(!l1.stock_continues(100,b,c));
    let d=DemandRef{decision:l1.revise(4,c.decision,DecisionCause::ChangedEvidence,
        &[Requirement{key:20,..requirement(0,5,false)}]).unwrap(),slot:0};
    assert!(!l1.stock_continues(4,c,d));
    let e=DemandRef{decision:l1.revise(5,d.decision,DecisionCause::ChangedEvidence,
        &[Requirement{key:20,deadline:Some(200),..requirement(0,5,false)}]).unwrap(),slot:0};
    assert!(!l1.stock_continues(5,d,e));
    l1.revoke(6,e.decision,DecisionCause::PlayerIntent).unwrap();
    let f=DemandRef{decision:l1.publish(7,DecisionCause::StrategicChoice,
        &[Requirement{key:20,deadline:Some(200),..requirement(0,5,false)}]).unwrap(),slot:0};
    assert!(!l1.stock_continues(7,e,f));
}

#[test]
fn ap075_stock_recall_is_atomic_and_old_lease_cannot_mutate_new_owner(){
    let mut l1=Mandates::new(16);
    let mut l2=DemandBook::new(16);
    let d=l1.publish(1,DecisionCause::StrategicChoice,&[requirement(0,1,false),requirement(1,1,false)]).unwrap();
    let a=DemandRef{decision:d,slot:0};
    let b=DemandRef{decision:d,slot:1};
    let old=l2.reserve_stock(2,&l1,a,71,10,true).unwrap();
    assert_eq!(l2.reassign_stock(3,&l1,old,b,99,true),Err(Error::WrongProduct));
    assert_eq!(l2.reassign_stock(3,&l1,old,b,10,false),Err(Error::Unauthorized));
    assert_eq!(l2.reassign_stock(3,&l1,old,DemandRef{slot:2,..b},10,true),Err(Error::Unauthorized));
    assert_eq!(l2.stock_lease(71),Some(old));
    let new=l2.reassign_stock(4,&l1,old,b,10,true).unwrap();
    assert_ne!(new.id,old.id);
    assert_eq!(l2.stock_lease(71),Some(new));
    assert_eq!(l2.reassign_stock(5,&l1,old,a,10,true),Err(Error::WrongReceipt));
    assert!(!l2.release_stock(5,old,StockRelease::Reassigned));
    assert_eq!(l2.stock_lease(71),Some(new));
    assert_eq!(l2.stock_leases().count(),1);
}

#[test]
fn ap077_recovery_stock_is_recomputed_after_recall(){
    use std::collections::BTreeMap;
    let mut l1=Mandates::new(16);
    let mut l2=DemandBook::new(16);
    let d=l1.publish(1,DecisionCause::StrategicChoice,&[requirement(0,2,false),requirement(1,1,false)]).unwrap();
    let a=DemandRef{decision:d,slot:0};let b=DemandRef{decision:d,slot:1};
    let old=l2.reserve_stock(2,&l1,a,71,10,true).unwrap();
    let other=l2.reserve_stock(2,&l1,a,72,10,true).unwrap();
    let held=BTreeMap::from([(71,old),(72,other),(73,old)]);
    assert_eq!(l2.held_count(a,&held),2);
    assert_eq!(l2.held_count(b,&held),0);
    assert_eq!(l2.reassign_stock(3,&l1,old,b,10,false),Err(Error::Unauthorized));
    assert_eq!(l2.held_count(a,&held),2);
    let moved=l2.reassign_stock(4,&l1,old,b,10,true).unwrap();
    assert_eq!(l2.held_count(a,&held),1);
    assert_eq!(l2.held_count(b,&held),0);
    // Even a return later to exactly the former demand has a new token.
    let returned=l2.reassign_stock(5,&l1,moved,a,10,true).unwrap();
    assert_ne!(returned.id,old.id);
    assert_eq!(l2.held_count(a,&held),1);
    assert!(l2.release_stock(6,other,StockRelease::ScopeReleased));
    assert_eq!(l2.held_count(a,&held),0);
}
