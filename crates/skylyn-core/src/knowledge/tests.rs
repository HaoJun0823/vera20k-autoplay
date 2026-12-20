use super::{Coverage, QueryBudget};
use super::time::{DeadlineFit, TickRange, deadline_fit, travel_lower_bound};
use super::economy::*;
use super::requirements::*;
use super::combat::*;
use crate::combat_value::Fire;

#[test]
fn time_bounds_and_unknown_deadline() {
    let t=TickRange::new(10,20).unwrap();
    assert_eq!(deadline_fit(100,Some(t),120),DeadlineFit::Within);
    assert_eq!(deadline_fit(100,Some(t),115),DeadlineFit::Possible);
    assert_eq!(deadline_fit(100,Some(t),109),DeadlineFit::TooLate);
    assert_eq!(deadline_fit(100,None,200),DeadlineFit::Unknown);
    assert_eq!(travel_lower_bound(11,3),Some(4));
    assert_eq!(travel_lower_bound(1,0),None);
    assert_eq!(TickRange::exact(u64::MAX).checked_add(TickRange::exact(1)),None);
}
fn scenario() -> CaptureScenario {
    CaptureScenario{horizon:100,arrival:TickRange::new(10,30).unwrap(),
        hold:TickRange::exact(90),costs:MoneyRange::exact(500),denied:Some(MoneyRange::exact(1000))}
}
#[test]
fn capture_startup_and_denial_are_separate_from_wallet() {
    let terms=CashTerms{startup:Some(1000),periodic:Periodic::Known{
        amount:100,period:20,first:TickRange::exact(20)}};
    let quote=project_capture(terms,scenario());
    assert_eq!(quote.startup,Some(MoneyRange::exact(1000)));
    assert_eq!(quote.recurring,MoneyRange::new(300,400));
    assert_eq!(quote.own_net,MoneyRange::new(800,900));
    assert_eq!(quote.relative_net,MoneyRange::new(1800,1900));
    let wallet=Liquidity{wallet:600,unpaid:200,protected:100};
    assert_eq!(wallet.free(),Some(300));
    assert_eq!(wallet.funding_gap(500),Some(200));
    assert_eq!(IncomeRate{credits:200,ticks:90}.wait_for(201),Some(91));
}
#[test]
fn recapture_unknown_phase_and_signed_cash() {
    let q=project_capture(CashTerms{startup:Some(0),periodic:Periodic::Unknown},scenario());
    assert_eq!(q.startup,Some(MoneyRange::exact(0)));
    assert_eq!(q.own_net,None);
    let mut s=scenario();
    s.arrival=TickRange::new(10,100).unwrap();
    s.denied=None;
    let q=project_capture(CashTerms{startup:Some(-100),periodic:Periodic::Known{
        amount:-10,period:20,first:TickRange::exact(20)}},s);
    assert_eq!(q.startup,MoneyRange::new(-100,0));
    assert_eq!(q.recurring,MoneyRange::new(-40,0));
    assert_eq!(q.relative_net,None);
    s.arrival=TickRange::exact(100);
    let q=project_capture(CashTerms{startup:None,periodic:Periodic::Unknown},s);
    assert_eq!(q.own_receipts,Some(MoneyRange::exact(0)));
    assert_eq!(q.own_net,Some(MoneyRange::exact(-500)));
}
#[test]
fn measured_income_uses_cumulative_and_resets_at_new_epoch() {
    let mut m=IncomeMeter::new(45,900,150);
    m.sample(0,0); m.sample(45,50); m.sample(149,100);
    assert_eq!(m.per(900),None);
    m.sample(200,1000);
    assert_eq!(m.per(900),Some(4500));
    m.sample(1,50);
    assert_eq!(m.per(900),None);
    m.sample(201,450);
    assert_eq!(m.per(900),Some(1800));
}
#[test]
fn reports_distinguish_and_or_and_unknown() {
    let clause=|observed|Clause{observed,providers:vec![1],providers_complete:true};
    let r=Report{branches:vec![
        Branch{clauses:vec![clause(Condition::Met),clause(Condition::Missing)]},
        Branch{clauses:vec![clause(Condition::Unknown)]},
    ]};
    assert_eq!(r.condition(),Condition::Unknown);
    assert!(r.providers_complete());
    assert_eq!(single_missing([Some(1),Some(2),Some(2)],|k|Some(k==1)),Some(2));
    assert_eq!(single_missing([Some(1),None],|_|Some(true)),None);
    assert!(all_clauses([vec![1,2],vec![3]],|k|k!=1));
}
fn recipe(alternatives:Vec<Vec<Vec<u8>>>,price:u64)->Acquisition<u8> {
    Acquisition::Modeled(Recipe{alternatives,price,serial_ticks:price})
}
#[test]
fn acquisition_routes_dedup_shared_dependencies_and_consider_alternatives() {
    let mut budget=QueryBudget::new(1024);
    let r=routes(&[1,2],&mut budget,8,|k|match k{
        1=>recipe(vec![vec![vec![3,4]]],10),
        2=>recipe(vec![vec![vec![3]]],20),
        3=>recipe(vec![vec![]],5),
        4=>recipe(vec![vec![]],50),
        _=>Acquisition::Unknown,
    });
    assert_eq!(r.coverage,Coverage::Complete);
    assert_eq!(r.routes.len(),2);
    assert_eq!(r.routes[0],Route{steps:vec![3,1,2],quoted_cost:35,serial_ticks:35});
    assert_eq!(r.routes[1].quoted_cost,85);
}
#[test]
fn acquisition_cycles_unknown_and_budget_do_not_become_no() {
    let quote=|k|match k{
        1=>recipe(vec![vec![vec![1,2,3]]],1),
        2=>Acquisition::Unknown,
        3=>Acquisition::Present,
        _=>Acquisition::Impossible,
    };
    let r=routes(&[1],&mut QueryBudget::new(128),8,quote);
    assert_eq!(r.coverage,Coverage::Partial);
    assert_eq!(r.cycles,1);
    assert_eq!(r.unknown,1);
    assert_eq!(r.routes.len(),1);
    let r=routes(&[1],&mut QueryBudget::new(2),8,quote);
    assert_eq!(r.coverage,Coverage::BudgetExhausted);
    assert!(r.routes.is_empty());
    let r=routes(&[1],&mut QueryBudget::new(1000),8,|_|recipe(vec![vec![vec![2;129]]],1));
    assert_eq!(r.coverage,Coverage::BudgetExhausted);
}
#[test]
fn alternative_weapons_and_distinct_actors() {
    let fast=Fire{volley:10,per90:120,unknown:false};
    let heavy=Fire{volley:100,per90:70,unknown:false};
    assert_eq!(best_alternative([WeaponOption::Direct(fast),WeaponOption::Direct(heavy)]),fast);
    assert!(best_alternative([WeaponOption::Unknown,WeaponOption::Direct(fast)]).unknown);
    let fire=distinct_fire([(1,fast),(1,fast),(2,heavy)]);
    assert_eq!(fire.per90,190);
    assert!(fire.unknown);
}
#[test]
fn repair_stalemate_and_exposure_include_withdrawal() {
    let shot=Fire{volley:0,per90:9000,unknown:false};
    assert_eq!(finish(9000,shot,Some(6000),600,180),Finish::NoNetEffect);
    assert_eq!(finish(9000,shot,None,1000,180),Finish::Unknown);
    assert_eq!(finish(9000,shot,Some(0),1000,89),Finish::OutsideHorizon);
    let r=exchange(20000,9000,shot,shot,30,90,30,Some(0),1000);
    assert_eq!(r.target_finish,Finish::Within(90));
    assert_eq!(r.incoming_damage,Some(15000));
    assert_eq!(r.remaining_hp,Some(5000));
    let r=exchange(20000,9000,shot,Fire{unknown:true,..shot},0,90,0,Some(0),1000);
    assert_eq!(r.remaining_hp,None);
}

#[test]
fn explicit_risk_tolerance_and_unknown_exposure() {
    use super::risk::{DamageRange,RiskFit,exposure,risk_fit};
    let shot=Fire{volley:1000,per90:9000,unknown:false};
    let loss=exposure(shot,TickRange::new(10,90).unwrap());
    assert_eq!(loss,Some(DamageRange{least:2000,most:10000}));
    assert_eq!(risk_fit(loss,10000),RiskFit::Within);
    assert_eq!(risk_fit(loss,5000),RiskFit::Conditional);
    assert_eq!(risk_fit(loss,1999),RiskFit::Excess);
    assert_eq!(risk_fit(exposure(Fire{unknown:true,..shot},TickRange::exact(90)),5000),RiskFit::Unknown);
    assert_eq!(super::risk::damage(Fire{per90:u64::MAX,..shot},u64::MAX),None);
}

#[test]
fn ap051_known_branch_survives_unknown_alternatives(){
    let r=Report{branches:vec![
        Branch{clauses:vec![Clause{observed:Condition::Missing,providers:vec![2,3],
            providers_complete:false},Clause{observed:Condition::Met,providers:vec![],providers_complete:false}]},
        Branch{clauses:vec![Clause{observed:Condition::Unknown,providers:vec![4],providers_complete:true}]},
    ]};
    assert_eq!(r.condition(),Condition::Unknown);
    assert!(!r.providers_complete());
    assert_eq!(r.witnessed_missing_branches(),vec![vec![vec![2,3]]]);
    let q=routes(&[1],&mut QueryBudget::new(128),4,|k|match k{
        1=>recipe(r.witnessed_missing_branches(),2000),
        2=>Acquisition::Unknown, // e.g. unavailable foreign plant
        3=>recipe(vec![vec![]],800),
        _=>Acquisition::Unknown
    });
    assert_eq!(q.coverage,Coverage::Partial);
    let paths:Vec<_>=q.affordable_witnesses(1,2800,None).collect();
    assert_eq!(paths.len(),1);
    assert_eq!(paths[0].steps,vec![3,1]);
    assert_eq!(paths[0].quoted_cost,2800);
    assert_eq!(q.affordable_witnesses(1,2799,None).count(),0);
    assert_eq!(q.affordable_witnesses(1,2800,Some(2800)).count(),0);
    assert_eq!(q.affordable_witnesses(3,2800,None).count(),0);
}

#[test]
fn ap051_completed_route_is_usable_when_other_work_is_truncated(){
    let q=routes(&[1],&mut QueryBudget::new(256),1,|k|match k{
        1=>recipe(vec![vec![vec![2,3]]],100),
        2=>recipe(vec![vec![]],50),
        3=>recipe(vec![vec![]],60),
        _=>Acquisition::Unknown
    });
    assert_eq!(q.coverage,Coverage::BudgetExhausted);
    assert_eq!(q.affordable_witnesses(1,150,None).count(),1);
    let none=routes(&[1],&mut QueryBudget::new(1),1,|_|recipe(vec![vec![]],100));
    assert_eq!(none.affordable_witnesses(1,1000,None).count(),0);
}

#[test]
fn ap051_unexplained_or_already_satisfied_branch_is_not_a_purchase(){
    let unknown=Branch{clauses:vec![Clause{observed:Condition::Missing,providers:vec![2],
        providers_complete:true},Clause{observed:Condition::Unknown,providers:vec![3],providers_complete:true}]};
    let empty=Branch{clauses:vec![Clause{observed:Condition::Missing,providers:vec![],providers_complete:false}]};
    assert!(Report{branches:vec![unknown,empty]}.witnessed_missing_branches().is_empty());
    let met=Branch{clauses:vec![Clause{observed:Condition::Met,providers:vec![2],providers_complete:true}]};
    let missing=Branch{clauses:vec![Clause{observed:Condition::Missing,providers:vec![3],providers_complete:true}]};
    assert!(Report{branches:vec![met,missing]}.witnessed_missing_branches().is_empty());
}

#[test]
fn ap051_income_route_protects_the_remaining_capital() {
    use super::portfolio::{Intent,Project,Situation,Candidate,Commitment,select_batch};
    let search=routes(&[1],&mut QueryBudget::new(128),4,|k|match k{
        1=>recipe(vec![vec![vec![2,3]]],2000),
        2=>Acquisition::Unknown,
        3=>recipe(vec![vec![]],800),
        _=>Acquisition::Unknown,
    });
    let route=search.affordable_witnesses(1,2800,None).next().unwrap();
    let income=Project{first:route.steps[0],first_cost:800,total_cost:route.quoted_cost,
        time:TickRange::exact(route.serial_ticks),intent:Intent::RestoreIncome,
        utility:1500,net_receipts:None,renewable:true,conditional:false};
    let barracks=Project{first:4,first_cost:500,total_cost:500,time:TickRange::exact(500),
        intent:Intent::EnableProduction,utility:500,net_receipts:None,renewable:false,conditional:false};
    let candidates=[
        Candidate{project:income,root:1,authority:3,line:1,continuing:false},
        Candidate{project:barracks,root:4,authority:4,line:1,continuing:false},
    ];
    let s=Situation{free:2800,working_income:false,core_danger:false,measured_rate:None};
    let batch=select_batch(s,&candidates,Commitment::default(),2);
    assert_eq!(batch.indices,vec![0]);
    assert_eq!(batch.first_cost,800);
    assert_eq!(batch.chain_cost,2800);
    assert!(select_batch(Situation{free:2799,..s},&candidates,Commitment::default(),2).indices.is_empty());
}
