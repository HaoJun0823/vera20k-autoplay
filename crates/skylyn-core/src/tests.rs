use std::collections::BTreeSet;
use super::*;
fn quote(key: u32, kind: ProjectKind, priority: u16) -> Quote<u32> {
    Quote { kind, key, price: 1200, operating_floor: 500, priority }
}

#[test]
fn core_risk_preserves_episode_but_revocation_removes_asset() {
    let mut risk = CoreRisk::default();
    risk.observe(10, [7], |_| true, 120);
    for t in [11, 30, 40, 50, 99, 129] {
        risk.observe(t, [], |_| true, 120);
        assert!(risk.active());
    }
    risk.observe(130, [], |_| true, 120);
    assert!(!risk.active());
    risk.observe(140, [7, 8], |_| true, 120);
    risk.observe(141, [], |id| id == 8, 120);
    assert_eq!(risk.assets().collect::<Vec<_>>(), vec![8]);
    risk.clear();
    assert!(!risk.active());
}

#[test]
fn lease_saves_then_purchases_using_same_quote() {
    let mut state = FundingLease::default();
    let q = quote(5, ProjectKind::CrossFacility, 10);
    assert_eq!(state.decide(100, 900, Some(1000), &[q]),
        Funding::Hold { quote: q, amount: 900 });
    assert_eq!(state.decide(200, 1699, Some(1000), &[q]),
        Funding::Hold { quote: q, amount: 1699 });
    assert_eq!(state.decide(201, 1700, Some(1000), &[q]), Funding::Purchase(q));
    state.finish_attempt(201);
    assert_eq!(state.decide(202, 9000, Some(1000), &[q]), Funding::Idle);
}

#[test]
fn higher_priority_cannot_renew_lease_or_cause_overdraw() {
    let mut state = FundingLease::default();
    let low = quote(1, ProjectKind::CrossUnit, 1);
    let high = quote(2, ProjectKind::BackupYard, 2);
    assert!(matches!(state.decide(0, 100, Some(500), &[low]), Funding::Hold{..}));
    assert_eq!(state.decide(899, 500, Some(500), &[high, low]),
        Funding::Hold { quote: high, amount: 500 });
    assert_eq!(state.decide(900, 500, Some(500), &[high]), Funding::Idle);
    assert_eq!(state.decide(1000, 5000, Some(500), &[high]), Funding::Idle);
    assert_eq!(state.decide(1350, 1700, None, &[high]), Funding::Purchase(high));
}

#[test]
fn missing_quote_and_no_income_do_not_lock_spending() {
    let mut state = FundingLease::default();
    let q = quote(1, ProjectKind::CrossUnit, 1);
    assert_eq!(state.decide(0, 100, None, &[q]), Funding::Idle);
    assert!(matches!(state.decide(1, 100, Some(5), &[q]), Funding::Hold{..}));
    assert_eq!(state.decide(2, 5000, Some(5), &[]), Funding::Idle);
    assert_eq!(state.decide(3, 5000, Some(5), &[q]), Funding::Idle);
}

#[test]
fn delivery_does_not_count_duplicate_or_lost_holder() {
    let mut d = DeliveryProgress::new(2);
    assert!(d.observe_holder(7));
    d.lose_holder(7);
    assert!(!d.observe_delivery(7));
    assert!(d.observe_holder(8));
    assert!(d.observe_delivery(8));
    assert!(!d.observe_holder(8));
    assert_eq!(d.remaining(), 1);
}

#[test]
fn reserve_loans_keep_local_strength_and_unique_ownership() {
    let facts=[
        DefenderFact{actor:1,points:200,local:true,loanable:true,previous_loan:false},
        DefenderFact{actor:2,points:200,local:true,loanable:true,previous_loan:false},
        DefenderFact{actor:3,points:200,local:true,loanable:true,previous_loan:false},
        DefenderFact{actor:4,points:100,local:false,loanable:true,previous_loan:true},
        DefenderFact{actor:5,points:900,local:false,loanable:false,previous_loan:false},
    ];
    assert_eq!(reserve_loans(&facts,2,400,4), BTreeSet::from([1,4]));
    assert!(reserve_loans(&facts,4,400,4).is_empty());
    assert!(reserve_loans(&[facts[0],facts[0]],0,0,4).is_empty());
}

#[test]
fn recovery_prefers_direct_yard_then_missing_dependencies() {
    let need = RecoveryNeed { yard: true, income: true, maker_factory: true,
        maker_prerequisite: true };
    assert_eq!(need.rank(AssetCapability { yard: true, ..Default::default() }), 4);
    assert_eq!(need.rank(AssetCapability { maker_factory: true, ..Default::default() }), 3);
    assert_eq!(need.rank(AssetCapability { maker_prerequisite: true, ..Default::default() }), 2);
    assert_eq!(need.rank(AssetCapability { income: true, ..Default::default() }), 1);
    assert_eq!(RecoveryNeed::default().rank(AssetCapability { yard: true, ..Default::default() }), 0);
}

#[test]
fn capital_policy_never_outbids_critical_work() {
    let safe = CapitalReadiness { authorized: true, sovereign_economy: true,
        critical_work: false, power_ready: true, essential_production_ready: true,
        available_fighters: 8 };
    assert!(safe.permits_projects());
    assert!(!CapitalReadiness { critical_work: true, ..safe }.permits_projects());
    assert!(!CapitalReadiness { authorized: false, ..safe }.permits_projects());
    assert_eq!(continuity_priority(false, 11, 2), None);
    assert_eq!(continuity_priority(false, 12, 2), Some(60));
    assert_eq!(continuity_priority(true, 8, 1), Some(100));
}
