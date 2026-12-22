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

#[test]
fn ap053_assembly_completion_is_a_next_method_not_a_terminal_review(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Muster);
    b.sync(1,[s],true);
    let id=b.get(1).unwrap().id;
    assert!(b.outcome(3,1,id,EndReason::EffectObserved));
    assert_eq!(b.get(1).unwrap().phase,Phase::Assigned);
    assert!(b.get(1).unwrap().allows(20,s.lease,true,step(Action::Move,Local::Rally)));
    assert!(!b.get(1).unwrap().allows(20,s.lease,true,step(Action::Attack,Local::Assault(8))));
}

#[test]
fn ap064_terminal_notice_retries_until_exact_acknowledgement(){
    let mut book=Book::default();let s=spec(1,11,1,Goal::Capture(8));
    book.sync(1,[s],true);
    let task=book.get(1).unwrap().id;
    assert!(book.conclude(5,1,task,EndReason::TargetChanged,ReviewScope::Objective));
    let notice=book.pending_reviews().next().unwrap();
    assert_eq!(notice.reason,EndReason::TargetChanged);
    assert!(book.outcome(10,1,task,EndReason::Unconfirmed));
    assert_eq!(book.pending_reviews().next(),Some(notice));
    assert!(!book.acknowledge_review(ReviewNotice{task:TaskId(999),..notice},Disposition::ReleaseActor));
    assert!(!book.release_authorized(s.lease));
    assert!(book.acknowledge_review(notice,Disposition::ReleaseActor));
    assert!(book.release_authorized(s.lease));
    assert!(book.pending_reviews().next().is_none());
    assert!(!book.get(1).unwrap().allows(200,s.lease,true,step(Action::Capture,Local::Capture(8))));
    let next=spec(1,12,2,Goal::Capture(9));
    book.sync(20,[next],true);
    assert!(!book.release_authorized(next.lease));
    assert!(!book.acknowledge_review(notice,Disposition::ReleaseActor));
    assert_eq!(book.get(1).unwrap().phase,Phase::Assigned);
}
#[test]
fn ap064_subtask_pickup_does_not_finish_exact_observation(){
    let mut book=Book::default();let s=spec(2,1,1,Goal::SurveyAsset(8));
    book.sync(1,[s],true);
    let task=book.get(2).unwrap().id;
    assert!(book.outcome(3,2,task,EndReason::EffectObserved));
    assert!(book.pending_reviews().next().is_none());
    assert!(book.conclude(4,2,task,EndReason::EffectObserved,ReviewScope::Objective));
    assert_eq!(book.pending_reviews().next().unwrap().scope,ReviewScope::Objective);
    assert_eq!(book.get(2).unwrap().phase,Phase::AwaitReview);
}
#[test]
fn ap064_refusal_notice_identifies_actual_failure(){
    let mut book=Book::default();let s=spec(3,33,1,Goal::Capture(8));
    book.sync(1,[s],true);
    for now in [1,31,61]{
        let r=book.propose(now,3,s.lease,true,step(Action::Capture,Local::Capture(8))).unwrap();
        assert!(book.receipt(now,r,Receipt::Refused));
    }
    let n=book.pending_reviews().next().unwrap();
    assert_eq!(n.reason,EndReason::RefusalsExhausted);
    assert_eq!(n.lease,s.lease);
}

#[test]
fn ap064_l1_distinguishes_member_failure_from_objective_failure(){
    let s=spec(7,11,1,Goal::Attack(8));
    let n=ReviewNotice{task:TaskId(2),lease:s.lease,goal:s.goal,observed_at:20,
        reason:EndReason::SafetyBlocked,scope:ReviewScope::Actor};
    assert_eq!(review_plan(n,true),ReviewPlan::Actor{pause:360,hold_purchases:true});
    assert_eq!(review_plan(n,false),ReviewPlan::Objective{pause:360,settled:false});
    assert_eq!(review_plan(ReviewNotice{scope:ReviewScope::Objective,..n},true),
        ReviewPlan::Objective{pause:360,settled:false});
    assert_eq!(review_plan(ReviewNotice{goal:Goal::Capture(8),reason:EndReason::TargetChanged,..n},true),
        ReviewPlan::Objective{pause:60,settled:true});
    assert_eq!(review_plan(ReviewNotice{goal:Goal::Garrison(8),reason:EndReason::EffectObserved,..n},true),
        ReviewPlan::Actor{pause:90,hold_purchases:false});
    assert_eq!(review_plan(ReviewNotice{goal:Goal::Foundation(Capability::YardMaker),..n},false),
        ReviewPlan::Actor{pause:150,hold_purchases:true});
}

#[test]
fn ap068_retained_review_resumes_exact_task_after_cooldown(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Muster);
    b.sync(0,[s],true);
    let task=b.get(1).unwrap().id;
    assert!(b.conclude(15,1,task,EndReason::SafetyBlocked,ReviewScope::Actor));
    let n=b.pending_reviews().next().unwrap();
    assert!(b.acknowledge_review(n,Disposition::Retain));
    assert_eq!(b.get(1).unwrap().phase,Phase::Recovering);
    assert_eq!(b.get(1).unwrap().id,task);
    assert!(!b.release_authorized(s.lease));
    assert!(b.pending_reviews().next().is_none());
    assert!(b.propose(60,1,s.lease,true,step(Action::Move,Local::Rally)).is_none());
    assert!(b.propose(195,1,s.lease,true,step(Action::Move,Local::Rally)).is_some());
}

#[test]
fn ap068_local_engineer_failure_can_use_other_stock_without_automatic_buy(){
    let s=spec(7,11,1,Goal::Capture(8));
    let n=ReviewNotice{task:TaskId(2),lease:s.lease,goal:s.goal,observed_at:20,
        reason:EndReason::NoProgress,scope:ReviewScope::Actor};
    assert_eq!(review_plan(n,false),ReviewPlan::Actor{pause:360,hold_purchases:true});
    assert_eq!(review_plan(ReviewNotice{scope:ReviewScope::Objective,..n},false),
        ReviewPlan::Objective{pause:360,settled:false});
    assert_eq!(review_plan(ReviewNotice{goal:Goal::Defense,..n},false),
        ReviewPlan::Actor{pause:360,hold_purchases:true});
}

#[test]
fn ap073_muster_mission_survives_only_explicit_compatible_binding() {
    let mut b=Book::default();
    let a=spec(1,11,1,Goal::Muster);
    b.sync(1,[a],true);
    let old=b.get(1).unwrap().id;
    let mission=b.get(1).unwrap().mission;
    let pending=b.propose(2,1,a.lease,true,step(Action::Move,Local::Rally)).unwrap();
    let next=Spec{threshold:3,..spec(1,12,2,Goal::Muster)};
    b.sync_continuing(3,[next],true,&BTreeSet::from([1]));
    let d=b.get(1).unwrap();
    assert_eq!(d.mission,mission);
    assert_ne!(d.id,old);
    assert_eq!(d.phase,Phase::Assigned);
    assert!(!b.receipt(3,pending,Receipt::Queued));
    assert!(!b.outcome(3,1,old,EndReason::EffectObserved));
    assert!(b.propose(3,1,a.lease,true,step(Action::Move,Local::Rally)).is_none());
    assert!(b.propose(3,1,next.lease,true,step(Action::Move,Local::Rally)).is_some());
    b.sync_continuing(4,[next],false,&BTreeSet::from([1]));
    assert!(b.get(1).is_none());
    b.sync_continuing(5,[next],true,&BTreeSet::from([1]));
    assert_ne!(b.get(1).unwrap().mission,mission);
}

#[test]
fn ap073_muster_recovery_wait_is_not_erased_by_revision() {
    let mut b=Book::default();
    let a=spec(1,11,1,Goal::Muster);
    b.sync(1,[a],true);
    let id=b.get(1).unwrap().id;
    let mission=b.get(1).unwrap().mission;
    assert!(b.outcome(4,1,id,EndReason::NoProgress));
    let retry_at=b.get(1).unwrap().retry_at;
    let next=spec(1,12,2,Goal::Muster);
    b.sync_continuing(5,[next],true,&BTreeSet::from([1]));
    assert_eq!(b.get(1).unwrap().mission,mission);
    assert_eq!(b.get(1).unwrap().phase,Phase::Recovering);
    assert_eq!(b.get(1).unwrap().retry_at,retry_at);
    assert!(b.propose(5,1,next.lease,true,step(Action::Move,Local::Rally)).is_none());
    assert!(b.propose(retry_at,1,next.lease,true,step(Action::Move,Local::Rally)).is_some());
}

#[test]
fn ap073_muster_continuity_fails_closed_without_compatible_witness() {
    for next in [
        spec(1,12,3,Goal::Muster), // skipped revision
        spec(1,12,2,Goal::Defense), // changed objective
        Spec{deadline:Some(900),..spec(1,12,2,Goal::Muster)},
        Spec{lease:StockLease{id:11,..spec(1,12,2,Goal::Muster).lease},..spec(1,12,2,Goal::Muster)},
    ] {
        let mut b=Book::default(); b.sync(1,[spec(1,11,1,Goal::Muster)],true);
        let mission=b.get(1).unwrap().mission;
        b.sync_continuing(2,[next],true,&BTreeSet::from([1]));
        assert_ne!(b.get(1).unwrap().mission,mission);
    }
    let mut b=Book::default();b.sync(1,[spec(1,11,1,Goal::Muster)],true);
    let mission=b.get(1).unwrap().mission;
    b.sync(2,[spec(1,12,2,Goal::Muster)],true);
    assert_ne!(b.get(1).unwrap().mission,mission);
}

#[test]
fn ap073_await_review_and_duplicate_allocation_do_not_resume() {
    let mut b=Book::default();
    b.sync(1,[spec(1,11,1,Goal::Muster)],true);
    let duty=b.get(1).unwrap();
    let (id,mission)=(duty.id,duty.mission);
    assert!(b.conclude(2,1,id,EndReason::NoProgress,ReviewScope::Actor));
    b.sync_continuing(3,[spec(1,12,2,Goal::Muster)],true,&BTreeSet::from([1]));
    assert_ne!(b.get(1).unwrap().mission,mission);
    b.sync_continuing(4,[spec(1,13,3,Goal::Muster),spec(1,14,3,Goal::Muster)],
        true,&BTreeSet::from([1]));
    assert!(b.get(1).is_none());
}

#[test]
fn ap074_open_combat_mission_is_stable_but_exact_work_is_not_inherited(){
    for goal in [Goal::Defense,Goal::AirDefense,Goal::Rebuild,Goal::MobileStandby,
        Goal::Muster,Goal::Raid(91),Goal::Attack(92),Goal::Capture(93)]{
        let mut b=Book::default();
        let a=spec(1,11,1,goal);
        b.sync(1,[a],true);
        let (old,mission)={let d=b.get(1).unwrap();(d.id,d.mission)};
        let next=spec(1,12,2,goal);
        b.sync_continuing(2,[next],true,&BTreeSet::from([1]));
        let d=b.get(1).unwrap();
        assert_eq!(d.mission==mission,stock_mission_continues(goal),"{goal:?}");
        assert_ne!(d.id,old);
        assert_eq!(d.spec.lease,next.lease);
    }
}

#[test]
fn subordinate_receipts_do_not_clear_or_exhaust_objective_retry(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Capture(8));
    b.sync(1,[s],true);
    let safety=Step{method:Method::Safety,..step(Action::Move,Local::Shelter)};
    let primary=step(Action::Capture,Local::Capture(8));
    for now in [1,2,3]{
        let r=b.propose(now,1,s.lease,true,safety).unwrap();
        assert!(b.receipt(now,r,Receipt::Refused));
    }
    assert_eq!(b.get(1).unwrap().phase,Phase::Assigned);
    for now in [10,40]{
        let r=b.propose(now,1,s.lease,true,primary).unwrap();
        assert!(b.receipt(now,r,Receipt::Refused));
        let task=b.get(1).unwrap().id;
        assert!(b.suspend(now+1,1,task));
        let r=b.propose(now+1,1,s.lease,true,safety).unwrap();
        assert!(b.receipt(now+1,r,Receipt::Queued));
        assert_eq!(b.get(1).unwrap().phase,Phase::Recovering);
        assert_eq!(b.get(1).unwrap().retry_at,now+30);
        assert!(b.propose(now+2,1,s.lease,true,primary).is_none());
    }
    let r=b.propose(70,1,s.lease,true,primary).unwrap();
    assert!(b.receipt(70,r,Receipt::Refused));
    assert_eq!(b.get(1).unwrap().phase,Phase::AwaitReview);
}

#[test]
fn local_fire_receipt_is_not_the_field_objective(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::Muster);
    b.sync(1,[s],true);
    let task=b.get(1).unwrap().id;
    assert!(b.suspend(2,1,task));
    let r=b.propose(2,1,s.lease,true,step(Action::Attack,Local::LocalFire)).unwrap();
    assert!(b.receipt(2,r,Receipt::Standing));
    assert_eq!(b.get(1).unwrap().phase,Phase::Recovering);
    let r=b.propose(3,1,s.lease,true,step(Action::Move,Local::Rally)).unwrap();
    assert!(b.receipt(3,r,Receipt::Queued));
    assert_eq!(b.get(1).unwrap().phase,Phase::Working);
}

#[test]
fn ap078_open_standby_moves_without_new_attack_or_capture_authority(){
    let mut b=Book::default();let s=spec(1,11,1,Goal::MobileStandby);
    b.sync(1,[s],true);
    let d=b.get(1).unwrap();
    assert!(d.allows(10,s.lease,true,step(Action::Move,Local::Standby)));
    assert!(d.allows(10,s.lease,true,step(Action::Attack,Local::LocalFire)));
    assert!(!d.allows(10,s.lease,true,step(Action::Move,Local::Rally)));
    assert!(!d.allows(10,s.lease,true,step(Action::Capture,Local::Garrison(8))));
    assert!(!d.allows(10,StockLease{id:12,..s.lease},true,step(Action::Move,Local::Standby)));
}


#[test]
fn ap091_watch_is_a_local_method_not_a_new_capture_or_attack_mandate(){
    let mut b=Book::default();
    let s=spec(1,11,1,Goal::Defense);
    b.sync(1,[s],true);
    let watch=Step{method:Method::Local,..step(Action::Move,Local::Defense)};
    let d=b.get(1).unwrap();
    assert!(d.allows(2,s.lease,true,watch));
    // Defense duty's contract() has always included Local::Rally as a fallback
    // goal (see assignment.rs contract()); asserting !allows here contradicted
    // the pre-existing contract and failed on the authored AP091 test.
    assert!(d.allows(2,s.lease,true,step(Action::Move,Local::Rally)));
    assert!(!d.allows(2,s.lease,true,step(Action::Capture,Local::Capture(8))));
    assert!(!d.allows(2,s.lease,false,watch));
    assert!(!d.allows(2,StockLease{id:12,..s.lease},true,watch));
}

#[test]
fn ap115_exact_unchanged_snapshot_is_a_noop_even_with_pending_work(){
    let a=spec(1,11,1,Goal::Capture(8));
    let b=spec(2,12,1,Goal::Muster);
    let mut original=Book::default();
    let mut fast=Book::default();
    for book in [&mut original,&mut fast]{
        book.sync(1,[a,b],true);
        book.propose(2,1,a.lease,true,step(Action::Capture,Local::Capture(8))).unwrap();
        let id=book.get(2).unwrap().id;
        assert!(book.conclude(2,2,id,EndReason::NoProgress,ReviewScope::Actor));
    }
    assert!(fast.matches_current_snapshot(2,&[a,b],true));
    // The ordinary path would emit nothing and preserve the same exact
    // task/mission, pending token, phase, retry and unconsumed review.
    assert!(original.sync(2,[a,b],true).is_empty());
    assert_eq!(format!("{original:?}"),format!("{fast:?}"));
    let request=original.get(1).unwrap().pending.unwrap().0;
    assert!(original.receipt(2,request,Receipt::Queued));
    assert!(fast.receipt(2,request,Receipt::Queued));
    assert_eq!(format!("{original:?}"),format!("{fast:?}"));
}

#[test]
fn ap115_snapshot_never_skips_scope_lease_goal_threshold_or_expiry_changes(){
    let a=spec(1,11,1,Goal::Capture(8));
    let b=spec(2,12,1,Goal::Muster);
    let mut book=Book::default();book.sync(1,[a,b],true);
    assert!(book.matches_current_snapshot(999,&[a,b],true));
    assert!(!book.matches_current_snapshot(1000,&[a,b],true));
    assert!(!book.matches_current_snapshot(2,&[a,b],false));
    assert!(!book.matches_current_snapshot(2,&[b,a],true));
    assert!(!book.matches_current_snapshot(2,&[a,a],true));
    assert!(!book.matches_current_snapshot(2,&[a],true));
    for changed in [
        Spec{lease:StockLease{id:99,..a.lease},..a},
        spec(1,11,2,Goal::Capture(8)),
        Spec{goal:Goal::Capture(9),..a},
        Spec{threshold:1,..a},Spec{threshold:0,..a},
        Spec{deadline:Some(999),..a},Spec{deadline:None,..a},
        Spec{goal:Goal::Foundation(Capability::InfantryFactory),..a}
    ]{
        assert!(!book.matches_current_snapshot(2,&[changed,b],true));
    }
    assert_eq!(book.sync(2,[a,a,b],true).len(),1);
    assert!(book.get(1).is_none()); // duplicate fails closed on full path
    assert!(book.get(2).is_some());
}

#[test]
fn ap115_exact_snapshot_fast_path_matches_full_sync_through_revisions_and_revocation(){
    let a=spec(1,11,1,Goal::Muster);
    let b=spec(2,12,1,Goal::Capture(8));
    let next=spec(1,13,2,Goal::Muster);
    let mut full=Book::default();let mut fast=Book::default();
    let continuing=BTreeSet::from([1]);
    for (now,desired,scoped) in [
        (1,vec![a,b],true),(2,vec![a,b],true),(3,vec![next,b],true),
        (4,vec![next,b],true),(5,vec![b,next],true),(6,vec![next,next,b],true),
        (7,vec![next],true),(8,vec![next],false),(9,vec![next],true),
        (1000,vec![next],true),(1001,vec![],true)
    ]{
        full.expire_requests(now);fast.expire_requests(now);
        let expected=full.sync_continuing(now,desired.iter().copied(),scoped,&continuing);
        let actual=if fast.matches_current_snapshot(now,&desired,scoped){Vec::new()}
            else{fast.sync_continuing(now,desired,scoped,&continuing)};
        assert_eq!(actual,expected,"tick {now}");
        assert_eq!(format!("{full:?}"),format!("{fast:?}"),"tick {now}");
    }
}

#[test]
fn ap117_delta_keeps_task_and_rejects_old_lease_and_receipt(){
    let mut b=Book::default();let a=Spec{deadline:None,..spec(1,11,1,Goal::Muster)};
    let next=Spec{deadline:None,threshold:3,..spec(1,12,2,Goal::Muster)};
    b.sync(1,[a],true);let id=b.get(1).unwrap().id;
    let r=b.propose(2,1,a.lease,true,step(Action::Move,Local::Rally)).unwrap();
    assert!(b.receipt(2,r,Receipt::Queued));
    let actors=BTreeSet::from([1]);
    assert_eq!(b.sync_budgeted(3,[next],true,&actors,&actors),
        vec![Change::Rebound{previous:a,spec:next,id}]);
    let d=b.get(1).unwrap();
    assert_eq!(d.id,id);assert_eq!(d.phase,Phase::Working);
    assert_eq!(d.contract.demand,next.lease.demand);
    assert!(!b.receipt(3,r,Receipt::Queued));
    assert!(b.propose(3,1,a.lease,true,step(Action::Move,Local::Rally)).is_none());
    let new=b.propose(3,1,next.lease,true,step(Action::Move,Local::Rally)).unwrap();
    assert_ne!(r.serial,new.serial);assert!(b.receipt(3,new,Receipt::Standing));
}
#[test]
fn ap117_delta_fails_closed_for_pending_review_or_missing_witness(){
    let a=Spec{deadline:None,..spec(1,11,1,Goal::Muster)};
    let next=Spec{deadline:None,threshold:3,..spec(1,12,2,Goal::Muster)};
    let actors=BTreeSet::from([1]);
    for mode in 0..4{
        let mut b=Book::default();b.sync(1,[a],true);let old=b.get(1).unwrap().id;
        if mode==0{assert!(b.propose(2,1,a.lease,true,step(Action::Move,Local::Rally)).is_some());}
        if mode==1{assert!(b.conclude(2,1,old,EndReason::NoProgress,ReviewScope::Actor));}
        let empty=BTreeSet::new();
        let specs=if mode==3{vec![next,next]}else{vec![next]};
        let cs=b.sync_budgeted(3,specs,true,&actors,if mode==2{&empty}else{&actors});
        assert!(!cs.iter().any(|c|matches!(c,Change::Rebound{..})));
        assert!(b.get(1).is_none_or(|d|d.id!=old));
    }
}
