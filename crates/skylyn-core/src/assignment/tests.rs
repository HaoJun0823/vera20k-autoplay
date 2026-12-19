use super::*;
use crate::contracts::{DecisionId,DecisionRef};
fn spec(actor:u64,id:u64,revision:u32,goal:Goal)->Spec{
    Spec{lease:StockLease{id,actor,demand:DemandRef{decision:DecisionRef{id:DecisionId(1),revision},slot:0}},
        goal,deadline:Some(1000),threshold:2}
}
fn step(action:Action,local_goal:Local)->Step<Action,Method,Local>{
    Step{action,method:Method::Native,local_goal,extra_cost:0,risk:Risk::Moderate}
}
#[test]
fn exact_capture_and_zero_resource_ceiling(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Capture(8));
    b.sync(1,[s],true);
    let d=b.get(1).unwrap();
    assert!(d.allows(10,s.lease,true,step(Action::Capture,Local::Capture(8))));
    assert!(!d.allows(10,s.lease,true,step(Action::Capture,Local::Capture(9))));
    assert!(!d.allows(10,s.lease,true,step(Action::Capture,Local::Shelter)));
    assert!(!d.allows(10,StockLease{id:12,..s.lease},true,step(Action::Capture,Local::Capture(8))));
    assert!(!d.allows(10,s.lease,false,step(Action::Capture,Local::Capture(8))));
    assert!(!d.allows(1000,s.lease,true,step(Action::Capture,Local::Capture(8))));
    assert!(!d.allows(10,s.lease,true,Step{extra_cost:1,..step(Action::Capture,Local::Capture(8))}));
}
#[test]
fn revision_retires_native_request_and_scope_retires_duty(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Capture(8));
    b.sync(1,[s],true);
    let old=b.propose(1,1,s.lease,true,step(Action::Capture,Local::Capture(8))).unwrap();
    let s2=spec(1,12,2,Goal::Capture(8));
    assert_eq!(b.sync(2,[s2],true).len(),2);
    assert!(!b.receipt(2,old,Receipt::Queued));
    assert_ne!(b.get(1).unwrap().id,old.task);
    b.sync(3,[s2],false);
    assert!(b.get(1).is_none());
}
#[test]
fn admission_never_proves_effect_and_refusals_request_review(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Capture(8));
    b.sync(1,[s],true);
    let r=b.propose(1,1,s.lease,true,step(Action::Capture,Local::Capture(8))).unwrap();
    assert!(b.receipt(1,r,Receipt::Queued));
    assert_eq!(b.get(1).unwrap().phase,Phase::Working);
    assert!(!b.receipt(1,r,Receipt::Standing));
    for now in [31,61,91]{
        let req=b.propose(now,1,s.lease,true,step(Action::Capture,Local::Capture(8))).unwrap();
        assert!(b.receipt(now,req,Receipt::Refused));
    }
    let d=b.get(1).unwrap();
    assert_eq!(d.phase,Phase::AwaitReview);
    assert!(!d.allows(300,s.lease,true,step(Action::Capture,Local::Capture(8))));
    assert!(d.allows(100,s.lease,true,Step{method:Method::Safety,..step(Action::Move,Local::Shelter)}));
}
#[test]
fn observed_subtasks_continue_only_within_declared_objective(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Survey);
    b.sync(1,[s],true);
    let id=b.get(1).unwrap().id;
    assert!(b.outcome(3,1,id,EndReason::TargetChanged));
    assert_eq!(b.get(1).unwrap().phase,Phase::Assigned);
    let s2=spec(1,12,2,Goal::Capture(8));
    b.sync(4,[s2],true);
    let id=b.get(1).unwrap().id;
    assert!(b.outcome(5,1,id,EndReason::TargetChanged));
    assert_eq!(b.get(1).unwrap().phase,Phase::AwaitReview);
    assert!(!b.get(1).unwrap().allows(100,s2.lease,true,step(Action::Capture,Local::Capture(9))));
}
#[test]
fn duplicate_actor_and_expired_duty_fail_closed(){
    let mut b=Book::default();
    let s=spec(1,11,1,Goal::Survey);
    b.sync(1,[s,spec(1,12,1,Goal::Capture(8))],true);
    assert!(b.get(1).is_none());
    b.sync(1000,[s],true);
    assert!(b.get(1).is_none());
}
#[test]
fn bridge_and_disarm_are_distinct_delegations(){
    let mut b=Book::default();
    let s=spec(1,11,1,Goal::BridgeRepair(8));
    b.sync(1,[s],true);
    let d=b.get(1).unwrap();
    assert!(d.allows(1,s.lease,true,step(Action::Capture,Local::Capture(8))));
    let disarm=Step{method:Method::Safety,..step(Action::Attack,Local::Disarm)};
    assert!(!d.allows(1,s.lease,true,disarm));
    let s=spec(1,12,2,Goal::EngineerStandby);
    b.sync(2,[s],true);
    assert!(b.get(1).unwrap().allows(2,s.lease,true,disarm));
    assert!(!b.get(1).unwrap().allows(2,s.lease,true,step(Action::Capture,Local::Capture(8))));
}
#[test]
fn actual_formation_and_replacements_are_batched(){
    let mut c=Cohort::default();
    let members=BTreeSet::from([1,2,3,4]);
    assert!(c.update(2,&members,&BTreeSet::from([1])).is_empty());
    assert_eq!(c.update(2,&members,&BTreeSet::from([1,2])),BTreeSet::from([1,2]));
    assert_eq!(c.update(2,&members,&BTreeSet::from([1,2,3])),BTreeSet::from([1,2]));
    assert_eq!(c.update(2,&members,&members),members);
    assert!(c.update(2,&BTreeSet::from([4]),&BTreeSet::from([4])).is_empty());
}
#[test]
fn repair_stalemate_requires_weapon_evidence_and_net_health(){
    let mut w=PressureWatch::new(0,100);
    assert!(!w.observe(450,100,0));
    assert!(w.observe(451,100,3));
    assert!(!w.observe(901,70,3));
    assert!(w.observe(1351,70,3));
}


#[test]
fn ap034_cohort_revisions_keep_only_matching_actual_members(){
    let mut old=Cohort::default();
    let actual=BTreeSet::from([1,2,3]);
    assert_eq!(old.update(3,&actual,&actual),actual);
    let mut revised=Cohort::default();
    revised.inherit(&old,&BTreeSet::from([1,2,4]),2);
    assert_eq!(revised.released(),&BTreeSet::from([1,2]));
    let mut changed=Cohort::default();
    changed.inherit(&old,&BTreeSet::from([1,4,5]),3);
    assert!(changed.released().is_empty());
}

#[test]
fn ap044_guard_requires_exact_site_and_lease_and_has_no_capture_authority(){
    let mut book=Book::default();
    let s=spec(5,12,1,Goal::ProtectIncome(90));
    book.sync(1,[s],true);
    let d=book.get(5).unwrap();
    assert!(d.allows(2,s.lease,true,step(Action::Move,Local::ProtectIncome(90))));
    assert!(d.allows(2,s.lease,true,step(Action::Attack,Local::ProtectIncome(90))));
    assert!(!d.allows(2,s.lease,true,step(Action::Move,Local::ProtectIncome(91))));
    assert!(!d.allows(2,s.lease,true,step(Action::Capture,Local::Capture(90))));
    assert!(!d.allows(2,StockLease{id:13,..s.lease},true,step(Action::Move,Local::ProtectIncome(90))));
    assert!(!d.allows(2,s.lease,false,step(Action::Move,Local::ProtectIncome(90))));
}


#[test]
fn ap047_single_replacement_requires_observed_arrival_beside_a_live_front(){
    let mut c=Cohort::default();let members=BTreeSet::from([1,2,3,4]);
    assert_eq!(c.update(2,&members,&BTreeSet::from([1,2])),BTreeSet::from([1,2]));
    assert_eq!(c.join_supported(&members,&BTreeSet::new()),BTreeSet::from([1,2]));
    assert_eq!(c.join_supported(&members,&BTreeSet::from([3,99])),BTreeSet::from([1,2,3]));
    assert_eq!(c.join_supported(&BTreeSet::from([3,4]),&BTreeSet::from([4])),BTreeSet::from([3]));
}

#[test]
fn ap048_support_duty_cannot_adopt_an_assault_or_other_front(){
    let mut book=Book::default();let s=spec(1,10,1,Goal::SupportFront(8));
    book.sync(0,[s],true);let d=book.get(1).unwrap();
    assert!(d.allows(1,s.lease,true,step(Action::Move,Local::SupportFront(8))));
    assert!(d.allows(1,s.lease,true,step(Action::Attack,Local::SupportFront(8))));
    assert!(!d.allows(1,s.lease,true,step(Action::Attack,Local::Assault(8))));
    assert!(!d.allows(1,s.lease,true,step(Action::Move,Local::SupportFront(9))));
    assert!(!d.allows(1,s.lease,true,step(Action::Move,Local::Rally)));
    assert!(!d.allows(1,s.lease,true,Step{extra_cost:1,..step(Action::Attack,Local::SupportFront(8))}));
    assert!(!d.allows(1,s.lease,false,step(Action::Move,Local::SupportFront(8))));
}
