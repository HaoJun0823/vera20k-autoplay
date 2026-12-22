use super::*;
use crate::{budget::Budget,demand::{DemandBook,Error as DemandError}};
fn full()->Scope{Scope{production:true,forces:true,abilities:true}}
fn base()->Facts{Facts{scope:full(),yard:true,refineries:1,active_miners:2,
    infantry_factory:true,vehicle_factory:true,economy_stable:true,miner_growth_ready:true,..Facts::default()}}
fn ready(key:u8,price:u64)->Product<u8>{Product{key,price,base_ticks:Some(120),
    suitability:100,readiness:Readiness::Ready}}
fn reserve()->Need{need(Goal::Reserve,Capability::LineCombat,Area::Delivery,
    Purpose::StrategicReserve,4,2,72,None,false)}
fn proposal(need:Need,stock_hint:u32,products:Vec<Product<u8>>)->Proposal<u8>{
    Proposal{need,stock_hint,products}
}
fn oil(id:u64,net:i64,entry:bool,safe:bool)->Asset{Asset{target:id,kind:AssetKind::Income,
    own_net:Some(MoneyRange::exact(net)),denial:None,distance:8,entry_candidate:entry,
    risk_known_acceptable:safe,contestable:!safe,control_stock:if safe{0}else{3},remembered:false,authored:false}}

#[test]
fn first_income_is_a_requirement_not_infinite_building() {
    let f=Facts{scope:full(),yard:true,opening:true,..Facts::default()};
    let plans=choose(f,&[]);
    assert!(plans.iter().any(|n|n.goal==Goal::Foundation(Capability::Refinery)&&n.threshold==1));
    assert!(!plans.iter().any(|n|matches!(n.goal,Goal::Reserve)));
    assert!(plans.iter().any(|n|matches!(n.goal,Goal::Foundation(Capability::VehicleFactory))));
    let f=Facts{power_short:true,power_plants:3,..f};
    assert!(choose(f,&[]).iter().any(|n|n.key.capability==Capability::PowerPlant&&n.threshold==4&&n.max_new==1));
}
#[test]
fn stalled_fleet_does_not_authorize_optional_miners() {
    let f=Facts{mining_capacity:Some(10),refinery_capacity:Some(3),mining_stalled:true,..base()};
    let plans=choose(f,&[]);
    let miners=plans.iter().find(|n|n.key.capability==Capability::Harvester).unwrap();
    assert_eq!(miners.threshold,2); // preserve real existing mining stock
    assert_eq!(miners.max_new,0);
    assert_eq!(plans.iter().find(|n|n.key.capability==Capability::Refinery).unwrap().threshold,1);
}
#[test]
fn oil_priority_is_not_service_value_and_contest_is_not_capture() {
    let hospital=Asset{kind:AssetKind::NeededService,own_net:None,..oil(2,0,true,true)};
    let plans=choose(base(),&[hospital,oil(1,600,true,true)]);
    assert!(plans.iter().any(|n|n.goal==Goal::Capture(1)&&n.threshold==1));
    assert!(!plans.iter().any(|n|n.goal==Goal::Capture(2)));
    let plans=choose(base(),&[hospital,oil(1,600,true,false)]);
    assert!(plans.iter().any(|n|n.goal==Goal::Contest(1)&&n.key.capability==Capability::Screen));
    assert!(!plans.iter().any(|n|n.goal==Goal::Capture(1)));
    let plans=choose(base(),&[Asset{contestable:false,..oil(1,600,false,false)}]);
    assert!(plans.iter().any(|n|n.goal==Goal::SurveyAsset(1)));
}
#[test]
fn ap066_timely_positive_oil_wins_over_distant_larger_nominal_return(){
    let f=Facts{existing_engineers:1,..base()};
    let near=Asset{distance:4,..oil(1,600,true,true)};
    let far=Asset{distance:30,..oil(2,800,true,true)};
    let chosen=choose(f,&[far,near]);
    let first=chosen.iter().find(|n|matches!(n.goal,Goal::Capture(_))).unwrap();
    assert_eq!(first.goal,Goal::Capture(1));
}
#[test]
fn active_asset_survives_minor_reordering_but_material_gain_can_change_choice() {
    let f=Facts{preferred_asset:Some(1),..base()};
    assert!(choose(f,&[oil(1,600,true,true),oil(2,800,true,true)]).iter().any(|n|n.goal==Goal::Capture(1)));
    assert!(choose(f,&[oil(1,600,true,true),oil(2,1400,true,true)]).iter().any(|n|n.goal==Goal::Capture(2)));
}
#[test]
fn emergency_preempts_contest_siege_reserve_and_expansion() {
    let f=Facts{emergency:true,home_raiders:3,air_threats:2,breach_target:Some(9),
        expand:true,raid_target:Some(10),..base()};
    let plans=choose(f,&[oil(1,1000,true,true)]);
    assert!(plans.iter().any(|n|n.goal==Goal::Defense&&n.threshold==4));
    assert!(plans.iter().any(|n|n.goal==Goal::AirDefense&&n.threshold==2));
    assert!(!plans.iter().any(|n|matches!(n.goal,Goal::Reserve|Goal::Capture(_)|Goal::Breach(_)|Goal::Expansion|Goal::Raid(_))));
}
#[test]
fn partial_scope_uses_same_contract_but_no_unrequested_force_orders() {
    let f=Facts{scope:Scope{production:true,..Scope::default()},offensive_target:Some(7),
        survey_needed:true,raid_target:Some(8),..base()};
    let plans=choose(f,&[oil(1,500,true,true)]);
    assert!(plans.iter().all(|n|!n.requires_forces));
    assert!(plans.iter().any(|n|n.goal==Goal::Foundation(Capability::Refinery)));
    let f=Facts{scope:Scope{forces:true,..Scope::default()},field_only:true,
        offensive_target:Some(7),offensive_size:5,..Facts::default()};
    let plans=choose(f,&[]);
    assert!(plans.iter().any(|n|n.goal==Goal::Attack(7)&&n.max_new==0));
}
#[test]
fn exact_substitute_price_ceiling_and_native_stock_gate_both_required() {
    let mut c=Council::new(32);
    let p=proposal(reserve(),0,vec![ready(1,500),ready(2,600),
        Product{readiness:Readiness::Prerequisites,..ready(3,200)}]);
    c.reconcile(10,full(),&[p],1000);
    let d=c.demand(10,Goal::Reserve).unwrap();
    let req=c.mandates().requirement(10,d).unwrap();
    assert_eq!(req.production,Some(PurchaseAllowance{quantity:1,total_cost:600}));
    assert!(c.allows_product(10,d,1,500));
    assert!(c.allows_product(10,d,2,550));
    assert!(!c.allows_product(10,d,1,501));
    assert!(!c.allows_product(10,d,3,200));
    let mut book=DemandBook::new(32);
    let mut wallet=Budget{free:1000,committed:0,income:None};
    let key=req.key;
    let usable=BTreeSet::from([7]);
    assert_eq!(book.propose_purchase(10,c.mandates(),d,&usable,key,500,true,&mut wallet),
        Err(DemandError::UnallocatedSupply));
    book.reserve_stock(10,c.mandates(),d,7,key,true).unwrap();
    assert!(book.propose_purchase(10,c.mandates(),d,&usable,key,500,true,&mut wallet).is_ok());
    assert_eq!(book.propose_purchase(10,c.mandates(),d,&usable,key,500,true,&mut wallet),
        Err(DemandError::AllowanceExceeded));
}
#[test]
fn needs_not_eligible_for_force_scope_are_revoked_immediately() {
    let mut c=Council::new(32);
    let n=choose(base(),&[oil(9,600,true,true)]).into_iter()
        .find(|n|n.goal==Goal::Capture(9)).unwrap();
    let p=proposal(n,0,vec![ready(1,500)]);
    c.reconcile(10,full(),&[p.clone()],1000);
    let d=c.demand(10,n.goal).unwrap();
    let changes=c.reconcile(11,Scope{production:true,..Scope::default()},&[p],1000);
    assert_eq!(changes[0].cause,DecisionCause::AuthorizationChanged);
    assert!(c.mandates().requirement(11,d).is_none());
    assert!(!c.allows_product(11,d,1,500));
}
#[test]
fn production_veto_keeps_force_duty_without_purchase_authority() {
    let mut c=Council::new(32);
    let n=choose(base(),&[oil(1,900,true,true)]).into_iter().find(|n|n.goal==Goal::Capture(1)).unwrap();
    let p=proposal(n,0,vec![ready(1,500)]);
    c.reconcile(10,full(),&[p.clone()],1000);
    let old=c.demand(10,n.goal).unwrap();
    c.reconcile(11,Scope{forces:true,..Scope::default()},&[p],1000);
    let current=c.demand(11,n.goal).unwrap();
    assert_ne!(current,old);
    assert!(c.mandates().requirement(11,old).is_none());
    assert!(c.mandates().requirement(11,current).unwrap().production.is_none());
}
#[test]
fn polls_and_cash_changes_do_not_renew_used_authorization() {
    let mut c=Council::new(32);
    let p=proposal(reserve(),0,vec![ready(1,500)]);
    c.reconcile(0,full(),&[p.clone()],500);
    let d=c.demand(0,Goal::Reserve).unwrap();
    assert_eq!(c.mandates().requirement(0,d).unwrap().production.unwrap().quantity,1);
    assert!(c.reconcile(120,full(),&[p.clone()],5000).is_empty());
    assert_eq!(c.demand(120,Goal::Reserve),Some(d));
    let review=Review{expected:d.decision,reason:ReviewReason::AllowanceExhausted,
        actual_gap:3,pending:1,unallocated:1};
    assert_eq!(c.authorize_review(121,full(),&p,review,5000),Err(Error::Unauthorized));
    let review=Review{unallocated:0,..review};
    let ch=c.authorize_review(121,full(),&p,review,5000).unwrap();
    assert_eq!(ch.previous,Some(d.decision));
    let new=c.demand(121,Goal::Reserve).unwrap();
    assert_ne!(new,d);
    assert_eq!(c.mandates().requirement(121,new).unwrap().production.unwrap().quantity,2);
    assert_eq!(c.authorize_review(122,full(),&p,review,5000),Err(Error::StaleDecision));
}
#[test]
fn first_fundable_tranche_is_explicit_change_and_allocation_is_priority_ordered() {
    let mut c=Council::new(32);
    let first=proposal(foundation(Capability::Refinery,1,116),0,vec![ready(5,1000)]);
    let second=proposal(reserve(),0,vec![ready(6,500)]);
    c.reconcile(0,full(),&[second.clone(),first.clone()],1000);
    let d=c.demand(0,first.need.goal).unwrap();
    let r=c.demand(0,Goal::Reserve).unwrap();
    assert!(c.mandates().requirement(0,d).unwrap().production.is_some());
    assert!(c.mandates().requirement(0,r).unwrap().production.is_none());
    let first=Proposal{stock_hint:1,..first};
    assert_eq!(c.reconcile(120,full(),&[second.clone(),first.clone()],1000).len(),1);
    let d2=c.demand(120,Goal::Reserve).unwrap();
    assert_ne!(r,d2);
    assert!(c.reconcile(240,full(),&[second,first],10000).is_empty());
}
#[test]
fn expiration_revokes_and_no_periodic_retry_without_explicit_review() {
    let mut c=Council::new(32);
    let mut n=reserve();n.window=Some(200);
    let p=proposal(n,0,vec![ready(1,500)]);
    c.reconcile(10,full(),&[p.clone()],2000);
    let d=c.demand(10,Goal::Reserve).unwrap();
    assert_eq!(c.demand(210,Goal::Reserve),None);
    c.reconcile(210,full(),&[p.clone()],2000);
    assert!(c.reconcile(330,full(),&[p.clone()],2000).is_empty());
    let review=Review{expected:d.decision,reason:ReviewReason::Deadline,actual_gap:1,pending:1,unallocated:0};
    assert_eq!(c.authorize_review(331,full(),&p,review,2000),Err(Error::Unauthorized));
    let ch=c.authorize_review(331,full(),&p,Review{pending:0,..review},2000).unwrap();
    assert_eq!(ch.previous,Some(d.decision));
    assert_ne!(c.demand(331,Goal::Reserve).unwrap().decision.id,d.decision.id);
}
#[test]
fn technology_support_requires_specific_breach_and_candidate() {
    let n=choose(Facts{breach_target:Some(42),..base()},&[]).into_iter()
        .find(|n|n.goal==Goal::Breach(42)).unwrap();
    let tech=technology_step(n,7).unwrap();
    assert_eq!(tech.goal,Goal::Technology{target:42,step:7});
    assert_eq!(tech.key.area,Area::Support{target:42,step:7});
    assert!(technology_step(reserve(),7).is_none());
    let mut c=Council::new(32);
    let blocked=proposal(n,0,vec![Product{readiness:Readiness::Prerequisites,..ready(5,1000)}]);
    c.reconcile(0,full(),&[blocked,proposal(tech,0,vec![ready(9,800)])],2000);
    let b=c.demand(0,n.goal).unwrap();let t=c.demand(0,tech.goal).unwrap();
    assert!(!c.allows_product(0,b,5,1000));
    assert!(c.allows_product(0,t,9,800));
    assert!(!c.allows_product(0,t,5,800));
}
#[test]
fn observed_capture_completion_revokes_exact_decision() {
    let mut c=Council::new(32);
    let n=choose(base(),&[oil(3,900,true,true)]).into_iter().find(|n|n.goal==Goal::Capture(3)).unwrap();
    c.reconcile(0,full(),&[proposal(n,0,vec![ready(1,500)])],1000);
    let d=c.demand(0,n.goal).unwrap();
    let changes=c.reconcile_completed(1,full(),&[],1000,&[n.goal]);
    assert_eq!(changes[0].cause,DecisionCause::GoalSatisfied);
    assert!(c.mandates().requirement(1,d).is_none());
}
#[test]
fn ambiguous_goal_is_not_an_extra_grant() {
    let mut c=Council::new(32);
    let p=proposal(reserve(),0,vec![ready(1,500)]);
    assert!(c.reconcile(0,full(),&[p.clone(),p],1000).is_empty());
    assert!(c.demand(0,Goal::Reserve).is_none());
}

#[test]
fn full_autoplay_requests_a_coherent_group_and_does_not_stockpile_as_reserve() {
    let f=Facts{offensive_size:9,existing_line:9,..base()};
    let rows=choose(f,&[]);
    assert!(rows.iter().any(|n|n.goal==Goal::Muster&&n.threshold==f.existing_line.clamp(1,16)&&n.max_new==0));
    assert!(!rows.iter().any(|n|n.goal==Goal::Reserve));
    let f=Facts{scope:Scope{production:true,..Scope::default()},..f};
    let rows=choose(f,&[]);
    assert!(!rows.iter().any(|n|n.goal==Goal::Reserve));
    let rows=choose(Facts{existing_line:1,readiness_size:Some(3),..f},&[]);
    assert!(rows.iter().any(|n|n.goal==Goal::Reserve&&n.purpose==Purpose::StrategicReserve&&n.max_new==1));
    assert!(!rows.iter().any(|n|n.goal==Goal::Muster));
}
#[test]
fn transient_engineer_intercept_uses_existing_stock_only() {
    let rows=choose(Facts{scope:full(),opening:true,yard:true,intercept_target:Some(3),..Facts::default()},
        &[oil(2,500,true,true)]);
    assert!(rows.iter().any(|n|n.goal==Goal::Intercept(3)&&n.max_new==0));
    assert!(rows.iter().any(|n|n.goal==Goal::Capture(2)));
}
#[test]
fn pure_air_threat_production_only_requests_aa_delivery_not_ground_spam() {
    let rows=choose(Facts{scope:Scope{production:true,..Scope::default()},home_raiders:2,
        air_threats:2,emergency:true,..base()},&[]);
    let aa=rows.iter().find(|n|n.goal==Goal::AirDefense).unwrap();
    assert_eq!(aa.key.area,Area::Delivery);
    assert!(!aa.requires_forces);
    assert!(!rows.iter().any(|n|n.goal==Goal::Defense));
}

#[test]
fn ap032_consumed_ceiling_releases_priority_envelope() {
    let mut c=Council::new(32);
    let high=proposal(foundation(Capability::Refinery,1,116),0,vec![ready(5,1000)]);
    let low=proposal(reserve(),0,vec![ready(6,500)]);
    let proposals=[high.clone(),low.clone()];
    c.reconcile(0,full(),&proposals,1000);
    let d=c.demand(0,high.need.goal).unwrap();
    let r=c.demand(0,low.need.goal).unwrap();
    assert!(c.mandates().requirement(0,r).unwrap().production.is_none());
    let usage=BTreeMap::from([(d.decision,(1,1000))]);
    c.reconcile_with_usage(120,full(),&proposals,1000,&[],&usage);
    assert_eq!(c.demand(120,high.need.goal),Some(d));
    let new=c.demand(120,low.need.goal).unwrap();
    assert_ne!(r,new);
    assert!(c.mandates().requirement(120,new).unwrap().production.is_some());
}

#[test]
fn ap032_expired_duty_renewal_is_not_new_purchase_authority() {
    let mut c=Council::new(32);
    let mut n=reserve();n.window=Some(200);
    let p=proposal(n,0,vec![ready(1,500)]);
    c.reconcile(10,full(),&[p.clone()],2000);
    let d=c.demand(10,n.goal).unwrap();
    c.reconcile(210,full(),&[p.clone()],2000);
    let review=Review{expected:d.decision,reason:ReviewReason::Deadline,
        actual_gap:2,pending:1,unallocated:1};
    let ch=c.renew_duty(211,full(),&p,review).unwrap();
    assert_eq!(ch.previous,Some(d.decision));
    let new=c.demand(211,n.goal).unwrap();
    assert!(!c.allows_product(211,new,1,500));
    assert!(c.reconcile(330,full(),&[p],10000).is_empty());
    assert!(!c.allows_product(330,new,1,500));
}

#[test]
fn ap032_critical_foundation_support_is_exact_and_production_scoped() {
    let p=foundation(Capability::Refinery,1,116);
    let support=infrastructure_step(p,7).unwrap();
    assert_eq!(support.goal,Goal::Infrastructure{capability:Capability::Refinery,step:7});
    assert_eq!(support.key.area,Area::Infrastructure{capability:Capability::Refinery,step:7});
    assert!(!support.requires_forces);
    assert!(infrastructure_step(reserve(),7).is_none());
    let mut c=Council::new(32);
    let scope=Scope{production:true,..Scope::default()};
    c.reconcile(0,scope,&[proposal(support,0,vec![ready(9,500)])],1000);
    let d=c.demand(0,support.goal).unwrap();
    assert!(c.allows_product(0,d,9,500));
    assert!(!c.allows_product(0,d,7,500));
}

#[test]
fn ap033_surplus_engineers_get_specific_stock_only_income_tasks(){
    let f=Facts{existing_engineers:3,..base()};
    let plans=choose(f,&[oil(1,1000,true,true),oil(2,800,true,true),oil(3,700,true,true),oil(4,900,true,false)]);
    assert!(plans.iter().any(|n|n.goal==Goal::Capture(1)&&n.max_new==1));
    for id in [2,3]{assert!(plans.iter().any(|n|n.goal==Goal::Capture(id)&&n.max_new==0));}
    assert!(!plans.iter().any(|n|n.goal==Goal::Capture(4)));
    assert!(plans.iter().any(|n|n.goal==Goal::EngineerStandby&&n.max_new==0));
}
#[test]
fn ap033_bridge_uses_existing_engineers_after_income(){
    let plans=choose(Facts{existing_engineers:1,bridge_target:Some(7),..base()},&[oil(1,1000,true,true)]);
    let capture=plans.iter().find(|n|n.goal==Goal::Capture(1)).unwrap();
    let bridge=plans.iter().find(|n|n.goal==Goal::BridgeRepair(7)).unwrap();
    assert_eq!(bridge.max_new,0);
    assert!(capture.priority>bridge.priority);
    assert!(!choose(Facts{bridge_target:Some(7),..base()},&[]).iter().any(|n|n.goal==Goal::BridgeRepair(7)));
}
#[test]
fn ap033_existing_scout_can_continue_without_new_production(){
    let plans=choose(Facts{existing_scouts:1,..base()},&[]);
    assert!(plans.iter().any(|n|n.goal==Goal::Survey&&n.max_new==0));
}


#[test]
fn ap034_opening_scout_and_stock_only_garrison_are_explicit(){
    let f=Facts{opening:true,mobile_control:1,existing_line:7,garrison:Some((33,3)),..base()};
    let plans=choose(f,&[]);
    let scout=plans.iter().find(|n|n.goal==Goal::Survey).unwrap();
    assert_eq!((scout.threshold,scout.max_new),(1,1));
    let g=plans.iter().find(|n|n.goal==Goal::Garrison(33)).unwrap();
    assert_eq!((g.threshold,g.max_new),(3,0));
    assert_eq!(g.key.capability,Capability::Occupier);
    let standby=plans.iter().find(|n|n.goal==Goal::MobileStandby).unwrap();
    assert_eq!(standby.max_new,0);
    assert!(!choose(Facts{opening:false,mobile_control:0,..f},&[]).iter().any(|n|n.goal==Goal::Survey));
    assert!(!choose(Facts{emergency:true,..f},&[]).iter().any(|n|n.goal==Goal::Garrison(33)));
}

#[test]
fn ap049_siege_does_not_purchase_a_fixed_screen(){
    let plans=choose(Facts{breach_target:Some(9),existing_line:7,..base()},&[]);
    let siege=*plans.iter().find(|n|n.goal==Goal::Breach(9)).unwrap();
    assert_eq!(siege.threshold,1);
    assert_eq!(siege.max_new,1);
    assert!(!plans.iter().any(|n|n.goal==Goal::ScreenBreach(9)));
}

#[test]
fn ap041_foundation_candidates_not_fixed_order_and_expand_on_pressure(){
    let f=Facts{scope:full(),yard:true,opening:true,power_short:true,mobile_control:1,..Facts::default()};
    let plans=choose(f,&[]);
    let power=*plans.iter().find(|n|n.goal==Goal::Foundation(Capability::PowerPlant)).unwrap();
    let barracks=*plans.iter().find(|n|n.goal==Goal::Foundation(Capability::InfantryFactory)).unwrap();
    let refinery=*plans.iter().find(|n|n.goal==Goal::Foundation(Capability::Refinery)).unwrap();
    assert_eq!(power.priority,barracks.priority);assert_eq!(barracks.priority,refinery.priority);
    let f=Facts{refineries:1,active_miners:1,refinery_capacity:Some(2),mining_capacity:Some(4),
        infantry_factory:true,economy_stable:true,power_short:false,miner_growth_ready:true,..f};
    let plans=choose(f,&[]);
    assert_eq!(plans.iter().find(|n|n.goal==Goal::Foundation(Capability::Refinery)).unwrap().threshold,1);
    assert_eq!(plans.iter().find(|n|n.goal==Goal::Foundation(Capability::Harvester)).unwrap().max_new,1);
    assert!(plans.iter().any(|n|n.goal==Goal::Survey&&n.max_new==1));
    assert!(plans.iter().any(|n|n.goal==Goal::Foundation(Capability::VehicleFactory)));
    let f=Facts{opening:false,vehicle_factory:true,active_miners:2,refinery_pressure:true,..f};
    assert_eq!(choose(f,&[]).iter().find(|n|n.goal==Goal::Foundation(Capability::Refinery)).unwrap().threshold,2);
}

#[test]
fn ap035_paid_capture_survives_fog_and_no_speculative_repurchase(){
    let remembered=Asset{remembered:true,authored:false,entry_candidate:false,risk_known_acceptable:false,
        contestable:false,..oil(7,1000,true,true)};
    let f=Facts{committed_capture:Some((7,1)),preferred_asset:Some(7),..base()};
    let prior=choose(f,&[oil(7,1000,true,true)]).into_iter().find(|n|n.goal==Goal::Capture(7)).unwrap();
    let plans=choose(f,&[remembered,oil(8,2000,true,true)]);
    let current=plans.into_iter().find(|n|n.goal==Goal::Capture(7)).unwrap();
    assert_eq!(prior,current); // same L1 mandate while exact delivery is in flight
    let f=Facts{committed_capture:None,existing_engineers:1,..f};
    let plans=choose(f,&[remembered]);
    assert!(plans.iter().any(|n|n.goal==Goal::Capture(7)&&n.max_new==0));
    let f=Facts{existing_engineers:0,..f};
    assert!(choose(f,&[remembered]).iter().any(|n|n.goal==Goal::SurveyAsset(7)));
    assert!(!choose(f,&[remembered]).iter().any(|n|n.goal==Goal::Capture(7)));
}

#[test]
fn ap035_stock_only_pool_sizes_do_not_revise_on_count_flicker(){
    let goals=|engineers,line|choose(Facts{existing_engineers:engineers,existing_line:line,..base()},&[]);
    let a=goals(1,3);let b=goals(2,4);
    for goal in [Goal::EngineerStandby,Goal::MobileStandby]{
        let one=a.iter().find(|n|n.goal==goal).unwrap();
        let two=b.iter().find(|n|n.goal==goal).unwrap();
        assert_eq!(one,two);assert_eq!(one.max_new,0);
    }
}

#[test]
fn ap035_opening_asset_survey_can_recall_general_scout_without_extra_purchase(){
    let f=Facts{opening:true,existing_scouts:1,..base()};
    let goals=choose(f,&[Asset{remembered:true,authored:false,entry_candidate:false,risk_known_acceptable:false,
        contestable:false,..oil(9,1000,true,true)}]);
    let general=*goals.iter().find(|n|n.goal==Goal::Survey).unwrap();
    let exact=*goals.iter().find(|n|n.goal==Goal::SurveyAsset(9)).unwrap();
    assert!(recall_allowed(general,exact));
    assert_eq!((general.max_new,exact.max_new),(0,0));
}

#[test]
fn ap041_mod_with_no_power_deficit_does_not_invent_power_requirement(){
    let f=Facts{scope:full(),yard:true,opening:true,power_plants:0,power_short:false,..Facts::default()};
    let goals=choose(f,&[]);
    assert!(!goals.iter().any(|n|n.goal==Goal::Foundation(Capability::PowerPlant)));
    assert!(goals.iter().any(|n|n.goal==Goal::Foundation(Capability::Refinery)));
    assert!(goals.iter().any(|n|n.goal==Goal::Foundation(Capability::InfantryFactory)));
}
#[test]
fn ap041_actual_paid_capture_survives_temporary_danger(){
    let f=Facts{committed_capture:Some((5,0)),existing_engineers:1,..base()};
    let unsafe_oil=oil(5,900,true,false);
    let plans=choose(f,&[unsafe_oil]);
    assert!(plans.iter().any(|n|n.goal==Goal::Capture(5)&&n.max_new==0));
    assert!(!plans.iter().any(|n|n.goal==Goal::Contest(5)));
}
#[test]
fn ap041_distinct_selected_substitute_requires_revision(){
    let mut c=Council::new(32);let s=full();let n=foundation(Capability::Refinery,1,108);
    c.reconcile(1,s,&[proposal(n,0,vec![ready(8,2000)])],3000);
    let old=c.demand(1,n.goal).unwrap();
    c.reconcile_selected(2,s,&[proposal(n,0,vec![ready(9,1800)])],3000,&[],&BTreeMap::new(),Some(n.goal));
    let new=c.demand(2,n.goal).unwrap();
    assert_ne!(old,new);
    assert!(c.allows_product(2,new,9,1800));assert!(!c.allows_product(2,old,8,2000));
}

#[test]
fn ap042_parallel_exact_substitutes_have_independent_revisions(){
    let mut c=Council::new(32);let s=full();
    let a=foundation(Capability::Refinery,1,108);
    let b=foundation(Capability::InfantryFactory,1,90);
    c.reconcile(1,s,&[proposal(a,0,vec![ready(1,1000)]),proposal(b,0,vec![ready(2,500)])],2000);
    let old_a=c.demand(1,a.goal).unwrap();let old_b=c.demand(1,b.goal).unwrap();
    c.reconcile_batch(2,s,&[proposal(a,0,vec![ready(3,1100)]),proposal(b,0,vec![ready(4,550)])],
        2000,&[],&BTreeMap::new(),&[a.goal,b.goal].into_iter().collect());
    let new_a=c.demand(2,a.goal).unwrap();let new_b=c.demand(2,b.goal).unwrap();
    assert_ne!(old_a,new_a);assert_ne!(old_b,new_b);
    assert!(c.allows_product(2,new_a,3,1100));assert!(c.allows_product(2,new_b,4,550));
    assert!(!c.allows_product(2,new_a,4,550));assert!(!c.allows_product(2,new_b,3,1100));
}

#[test]
fn ap043_contextual_force_demand_is_not_rounded_to_fixed_batch(){
    let f=Facts{offensive_target:Some(8),offensive_size:3,existing_line:3,..base()};
    let needs=choose(f,&[]);
    assert!(needs.iter().any(|n|n.goal==Goal::Attack(8)&&n.threshold==3));
}

#[test]
fn ap044_income_protection_is_exact_stock_only_and_releases_for_emergency(){
    let f=Facts{protect_income:Some((44,8)),..base()};
    let rows=choose(f,&[]);
    let protect=*rows.iter().find(|r|r.goal==Goal::ProtectIncome(44)).unwrap();
    assert_eq!(protect.key.area,Area::Target(44));
    assert_eq!((protect.threshold,protect.max_new),(3,0));
    assert!(!choose(Facts{emergency:true,..f},&[]).iter().any(|n|n.goal==protect.goal));
    assert!(!choose(Facts{scope:Scope{production:true,..Scope::default()},..f},&[])
        .iter().any(|n|n.goal==protect.goal));
}
#[test]
fn ap044_early_existing_raider_not_a_purchase_script(){
    let f=Facts{scope:full(),yard:true,raid_target:Some(55),raid_stock_only:true,..Facts::default()};
    assert!(choose(f,&[]).iter().any(|n|n.goal==Goal::Raid(55)&&n.max_new==0));
    assert!(!choose(Facts{raid_stock_only:false,..f},&[]).iter().any(|n|n.goal==Goal::Raid(55)));
    assert!(!choose(Facts{emergency:true,..f},&[]).iter().any(|n|n.goal==Goal::Raid(55)));
}

#[test]
fn ap044_take_safe_income_before_unqualified_remote_prize(){
    let unsafe_big=Asset{control_stock:0,..oil(7,4000,true,false)};
    let safe=oil(8,600,true,true);
    let f=Facts{opening:true,economy_stable:false,..base()};
    let plans=choose(f,&[unsafe_big,safe]);
    assert!(plans.iter().any(|n|n.goal==Goal::Capture(8)));
    let plans=choose(f,&[unsafe_big]);
    assert!(!plans.iter().any(|n|n.goal==Goal::Contest(7)));
    assert!(plans.iter().any(|n|n.goal==Goal::SurveyAsset(7)));
    let plans=choose(f,&[Asset{control_stock:2,..unsafe_big}]);
    assert!(plans.iter().any(|n|n.goal==Goal::Contest(7)&&n.threshold==2&&n.max_new==0));
}

#[test]
fn ap044_committed_contest_keeps_exact_stock_duty_through_temporary_bad_quotation(){
    let contested=Asset{control_stock:0,..oil(11,800,true,false)};
    let f=Facts{committed_contest:Some((11,2)),..base()};
    let rows=choose(f,&[contested,oil(12,2000,true,true)]);
    assert!(rows.iter().any(|n|n.goal==Goal::Contest(11)&&n.threshold==2&&n.max_new==0));
    let rows=choose(f,&[oil(11,800,true,true)]);
    assert!(rows.iter().any(|n|n.goal==Goal::Capture(11)));
}


#[test]
fn ap045_incremental_income_requires_positive_worker_witness(){
    let f=Facts{active_miners:1,mining_capacity:Some(5),refinery_capacity:Some(3),
        mining_stalled:false,miner_growth_ready:false,..base()};
    let work=|f:Facts|choose(f,&[]).into_iter().find(|n|n.goal==Goal::Foundation(Capability::Harvester)).unwrap();
    assert_eq!(work(f).max_new,0); // unknown evidence is not a stall or purchase.
    assert_eq!(work(Facts{active_miners:0,..f}).max_new,1); // last-worker recovery
    assert_eq!(work(Facts{miner_growth_ready:true,..f}).max_new,1);
    let q=Facts{active_miners:2,miner_growth_ready:true,refinery_pressure:true,..f};
    assert_eq!(work(q).max_new,0);
    assert_eq!(choose(q,&[]).iter().find(|n|n.goal==Goal::Foundation(Capability::Refinery)).unwrap().max_new,1);
    assert_eq!(choose(Facts{mining_stalled:true,..q},&[]).iter().find(|n|
        n.goal==Goal::Foundation(Capability::Refinery)).unwrap().max_new,0);
}


#[test]
fn ap046_physical_front_is_not_an_acquisition_and_beats_speculative_breach(){
    let f=Facts{offensive_target:Some(8),offensive_size:2,breach_target:Some(9),
        economy_stable:false,offensive_window:Some(750),..base()};
    let needs=choose(f,&[]);
    assert!(needs.iter().any(|n|n.goal==Goal::Attack(8)&&n.threshold==2&&n.max_new==0&&n.window==Some(750)));
    assert!(!needs.iter().any(|n|matches!(n.goal,Goal::Breach(_))));
}
#[test]
fn ap046_exact_preparation_buys_only_one_with_stable_economy(){
    let f=Facts{offensive_target:Some(8),offensive_size:5,offensive_preparation:true,..base()};
    assert!(choose(f,&[]).iter().any(|n|n.goal==Goal::Attack(8)&&n.threshold==5&&n.max_new==1));
    assert!(!choose(Facts{economy_stable:false,..f},&[]).iter().any(|n|n.goal==Goal::Attack(8)));
    assert!(!choose(Facts{emergency:true,..f},&[]).iter().any(|n|n.goal==Goal::Attack(8)));
    assert!(choose(Facts{scope:Scope{forces:true,..Scope::default()},..f},&[])
        .iter().any(|n|n.goal==Goal::Attack(8)&&n.max_new==0));
}
#[test]
fn ap046_readiness_has_positive_l1_evidence_and_can_be_recalled(){
    let f=Facts{existing_line:1,readiness_size:Some(3),..base()};
    let needs=choose(f,&[]);
    let muster=*needs.iter().find(|n|n.goal==Goal::Muster).unwrap();
    assert_eq!((muster.threshold,muster.max_new),(3,1));
    let attack=choose(Facts{offensive_target:Some(4),offensive_size:2,..f},&[])
        .into_iter().find(|n|n.goal==Goal::Attack(4)).unwrap();
    assert!(recall_allowed(muster,attack));
    assert!(choose(Facts{existing_line:3,..f},&[]).iter().any(|n|n.goal==Goal::Muster&&n.max_new==0));
}

#[test]
fn ap048_pure_support_stock_has_a_no_purchase_standby(){
    let goals=choose(Facts{existing_line:0,existing_support:2,..base()},&[]);
    let standby=goals.iter().find(|n|n.goal==Goal::MobileStandby).unwrap();
    assert_eq!(standby.key.capability,Capability::CombatSupport);
    assert_eq!(standby.max_new,0);
    let support=Need{goal:Goal::SupportFront(8),key:NeedKey{capability:Capability::CombatSupport,area:Area::Target(8)},
        purpose:Purpose::Defense,threshold:1,max_new:0,priority:89,window:Some(900),requires_forces:true};
    assert!(recall_allowed(*standby,support));
    assert!(!recall_allowed(support,*standby));
    assert!(!goals.iter().any(|n|matches!(n.goal,Goal::SupportFront(_))));
}

#[test]
fn ap053_capture_projects_are_independent_and_retain_paid_targets(){
    let sites=[oil(1,1100,true,true),oil(2,1000,true,true),oil(3,900,true,true),oil(4,800,true,true)];
    let plans=choose(base(),&sites);
    assert_eq!(plans.iter().filter(|n|matches!(n.goal,Goal::Capture(_))&&n.max_new==1).count(),4);
    let fog=Asset{remembered:true,authored:false,entry_candidate:false,risk_known_acceptable:false,..sites[1]};
    let actual=[sites[0],fog,sites[2],sites[3]];
    let plans=choose_with_commitments(base(),&actual,&[(2,1)]);
    assert!(plans.iter().any(|n|n.goal==Goal::Capture(2)&&n.max_new==1&&n.priority==112));
    let plans=choose(Facts{scope:Scope{forces:true,..Scope::default()},existing_engineers:0,..base()},&sites);
    assert_eq!(plans.iter().filter(|n|matches!(n.goal,Goal::Capture(_))).count(),1);
}


#[test]
fn ap060_authored_opportunity_is_conditional_and_multiple_scouts_are_not_a_script(){
    let a=Asset{authored:true,..oil(11,700,true,true)};
    let f=Facts{scope:full(),yard:true,opening:true,mobile_control:3,..Facts::default()};
    let goals=choose(f,&[a]);
    assert!(goals.iter().any(|n|n.goal==Goal::Capture(11)&&n.max_new==1));
    assert!(goals.iter().any(|n|n.goal==Goal::Survey&&n.threshold==3&&n.max_new==1));
    assert!(!choose(Facts{mobile_control:0,..f},&[]).iter().any(|n|n.goal==Goal::Survey));
}
#[test]
fn ap060_stock_can_work_before_income_but_no_new_army_is_authorized(){
    let f=Facts{scope:full(),existing_line:5,economy_stable:false,yard:true,..Facts::default()};
    assert!(choose(f,&[]).iter().any(|n|n.goal==Goal::Muster&&n.threshold==5&&n.max_new==0));
}

#[test]
fn ferry_is_a_stock_only_pair_under_forces_authority(){
    let f=Facts{ferry_target:Some(42),..base()};
    let ferry=choose(f,&[]).into_iter().filter(|n|matches!(n.goal,Goal::FerryPassenger(_)|Goal::FerryCarrier(_))).collect::<Vec<_>>();
    assert_eq!(ferry.len(),2);
    assert!(ferry.iter().all(|n|n.max_new==0&&n.threshold==1&&n.requires_forces));
    assert!(ferry.iter().any(|n|n.goal==Goal::FerryPassenger(42)&&n.key.capability==Capability::Engineer));
    assert!(ferry.iter().any(|n|n.goal==Goal::FerryCarrier(42)&&n.key.capability==Capability::Transport));
    for f in [Facts{emergency:true,..f},Facts{scope:Scope{production:true,forces:false,abilities:true},..f}]{
        assert!(!choose(f,&[]).iter().any(|n|matches!(n.goal,Goal::FerryPassenger(_)|Goal::FerryCarrier(_))));
    }
}

#[test]
fn regional_observation_reserves_existing_scout_without_buying_one(){
    let f=Facts{existing_scouts:2,mobile_control:2,regional_survey:Some(43),..base()};
    let goals=choose(f,&[]);
    let exact=goals.iter().find(|n|n.goal==Goal::SurveyAsset(43)).unwrap();
    assert_eq!((exact.threshold,exact.max_new),(1,0));
    let general=goals.iter().find(|n|n.goal==Goal::Survey).unwrap();
    assert_eq!((general.threshold,general.max_new),(1,0));
    assert!(recall_allowed(*general,*exact));
    for f in [Facts{existing_scouts:0,..f},Facts{emergency:true,..f},Facts{recovery:true,..f},
        Facts{scope:Scope{production:true,forces:false,abilities:true},..f}]{
        assert!(!choose(f,&[]).iter().any(|n|n.goal==Goal::SurveyAsset(43)));
    }
}

fn ap069_supply(demand:DemandRef,n:Need,tick:Tick,usable:u32,pending:u32,external:u32,free:u32)->SupplyReport{
    SupplyReport{demand,key:n.key,observed_at:tick,
        progress:crate::demand::Progress{threshold:n.threshold,usable,pending,unallocated:free},external}
}

#[test]
fn ap069_selected_first_step_is_exact_and_deferral_does_not_change_duty(){
    let mut c=Council::new(32);
    let n=reserve();
    let p=proposal(n,0,vec![ready(1,100),ready(2,500)]);
    let mut selected=BTreeMap::new();
    c.reconcile_portfolio(0,full(),&[p.clone()],5000,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let d=c.demand(0,n.goal).unwrap();
    let r=c.records().next().unwrap();
    assert_eq!(r.need,n);assert_eq!(r.candidates.len(),2);
    assert!(r.allowance.is_none());
    assert!(!c.allows_product(0,d,1,100));
    selected.insert(n.goal,2);
    c.reconcile_portfolio(1,full(),&[p.clone()],5000,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let d=c.demand(1,n.goal).unwrap();
    assert!(c.allows_product(1,d,2,500));assert!(!c.allows_product(1,d,1,100));
    assert_eq!(c.records().next().unwrap().allowance.unwrap().quantity,1);
    selected.clear();
    assert!(c.reconcile_portfolio(2,full(),&[p],5000,&[],&BTreeMap::new(),&selected,&BTreeMap::new()).is_empty());
    assert_eq!(c.demand(2,n.goal),Some(d));
    assert_eq!(c.records().next().unwrap().need,n);
    assert!(!c.allows_product(2,d,2,500));
}

#[test]
fn ap069_hillbtwn_one_of_four_replenishes_only_after_exact_new_gap(){
    let mut c=Council::new(32);
    let n=need(Goal::Attack(943),Capability::LineCombat,Area::Target(943),
        Purpose::ImmediateTask,4,1,90,Some(3762),true);
    let p=proposal(n,0,vec![ready(134,100)]);
    let selected=[(n.goal,134)].into_iter().collect();
    c.reconcile_portfolio(6495,full(),&[p.clone()],5920,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let d=c.demand(6495,n.goal).unwrap();
    assert_eq!(c.records().next().unwrap().allowance.unwrap().quantity,1);
    let usage=[(d.decision,(1,100))].into_iter().collect();
    let p=proposal(n,1,vec![ready(134,100)]);
    let mut reports=BTreeMap::new();
    reports.insert(n.goal,ap069_supply(d,n,6551,0,1,0,0));
    // Native work still in flight: no auto-renew or lease churn.
    assert!(c.reconcile_portfolio(6555,full(),&[p.clone()],6000,&[],&usage,&BTreeMap::new(),&reports).is_empty());
    assert_eq!(c.demand(6555,n.goal),Some(d));
    assert!(c.reconcile_portfolio(6556,full(),&[p.clone()],6000,&[],&usage,&selected,&reports).is_empty());
    // The actual delivered actor, three still missing and no queued work.
    reports.insert(n.goal,ap069_supply(d,n,6570,1,0,0,0));
    let changes=c.reconcile_portfolio(6571,full(),&[p.clone()],6000,&[],&usage,&selected,&reports);
    assert_eq!(changes.len(),1);
    let next=c.demand(6571,n.goal).unwrap();
    assert_ne!(next,d);
    assert_eq!(c.records().next().unwrap().need.threshold,4);
    assert_eq!(c.records().next().unwrap().allowance.unwrap().quantity,1);
    assert!(!c.allows_product(6571,d,134,100));
    assert!(c.allows_product(6571,next,134,100));
    // Old report cannot be replayed against new revision.
    let usage=[(next.decision,(1,100))].into_iter().collect();
    assert!(c.reconcile_portfolio(6572,full(),&[p],6000,&[],&usage,&selected,&reports).is_empty());
}

#[test]
fn ap069_gap_uses_real_stock_and_refuses_stale_or_covered_reports(){
    let mut c=Council::new(32);
    let n=reserve();let p=proposal(n,1,vec![ready(1,500)]);
    let selected=[(n.goal,1)].into_iter().collect();
    c.reconcile_portfolio(0,full(),&[p.clone()],2000,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let d=c.demand(0,n.goal).unwrap();
    let usage=[(d.decision,(1,500))].into_iter().collect();
    for (r,tick) in [
        (ap069_supply(d,n,1,1,0,0,0),122), // too old
        (ap069_supply(d,n,122,1,0,0,1),122), // available stock must be allocated
        (ap069_supply(d,n,122,1,0,3,0),122), // exact held native/recovery coverage
        (ap069_supply(d,n,122,1,1,0,0),122), // existing paid work
    ]{
        let reports=[(n.goal,r)].into_iter().collect();
        assert!(c.reconcile_portfolio(tick,full(),&[p.clone()],12000,&[],&usage,&selected,&reports).is_empty());
        assert_eq!(c.demand(tick,n.goal),Some(d));
    }
    // Explicit player/host production scope changed: never mint authority.
    let reports=[(n.goal,ap069_supply(d,n,123,1,0,0,0))].into_iter().collect();
    c.reconcile_portfolio(123,Scope{production:false,..full()},&[p],12000,&[],&usage,&selected,&reports);
    let next=c.demand(123,n.goal).unwrap();
    assert!(!c.allows_product(123,next,1,500));
}

#[test]
fn ap069_missing_factory_remains_a_need_while_its_product_is_blocked(){
    let f=Facts{infantry_factory:false,home_raiders:12,..base()};
    let goals=choose(f,&[]);
    let n=*goals.iter().find(|r|r.goal==Goal::Foundation(Capability::InfantryFactory)).unwrap();
    let mut c=Council::new(32);
    let blocked=proposal(n,0,vec![Product{readiness:Readiness::Prerequisites,..ready(4,500)}]);
    c.reconcile_portfolio(17296,full(),&[blocked],24000,&[],&BTreeMap::new(),&BTreeMap::new(),&BTreeMap::new());
    let d=c.demand(17296,n.goal).unwrap();
    assert_eq!(c.records().next().unwrap().need.max_new,1);
    assert!(!c.allows_product(17296,d,4,500));
    let selected=[(n.goal,4)].into_iter().collect();
    c.reconcile_portfolio(17400,full(),&[proposal(n,0,vec![ready(4,500)])],24000,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let next=c.demand(17400,n.goal).unwrap();
    assert!(c.allows_product(17400,next,4,500));
    assert!(goals.iter().any(|r|r.goal==Goal::Defense&&r.threshold>8));
}

#[test]
fn ap069_independent_measured_muster_even_with_stock_front_or_siege(){
    let f=Facts{offensive_target:Some(943),offensive_size:2,existing_line:2,
        readiness_size:Some(6),home_raiders:10,..base()};
    let goals=choose(f,&[]);
    assert!(goals.iter().any(|r|r.goal==Goal::Attack(943)&&r.max_new==0));
    assert!(goals.iter().any(|r|r.goal==Goal::Muster&&r.threshold==6&&r.max_new==1));
    assert!(!choose(Facts{readiness_size:None,..f},&[]).iter().any(|r|r.goal==Goal::Muster&&r.max_new>0));
    let siege=Facts{offensive_target:None,breach_target:Some(44),..f};
    assert!(choose(siege,&[]).iter().any(|r|r.goal==Goal::Muster&&r.max_new==1));
    assert!(!choose(Facts{emergency:true,..f},&[]).iter().any(|r|r.goal==Goal::Muster&&r.max_new>0));
}

#[test]
fn ap069_expired_deferred_duty_can_renew_without_spending_authority(){
    let mut c=Council::new(32);
    let n=Need{window:Some(200),..reserve()};
    let p=proposal(n,0,vec![ready(1,500)]);
    let selected=[(n.goal,1)].into_iter().collect();
    c.reconcile_portfolio(0,full(),&[p.clone()],5000,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let old=c.demand(0,n.goal).unwrap();
    c.reconcile_portfolio(200,full(),&[p.clone()],5000,&[],&BTreeMap::new(),&BTreeMap::new(),&BTreeMap::new());
    assert!(c.demand(200,n.goal).is_none());
    let request=Review{expected:old.decision,reason:ReviewReason::Deadline,
        actual_gap:4,pending:0,unallocated:0};
    c.renew_duty(200,full(),&p,request).unwrap();
    let current=c.demand(200,n.goal).unwrap();
    assert_eq!(c.records().next().unwrap().need,n);
    assert!(!c.allows_product(200,current,1,500));
    let reports=[(n.goal,ap069_supply(current,n,201,0,0,0,0))].into_iter().collect();
    c.reconcile_portfolio(201,full(),&[p],5000,&[],&BTreeMap::new(),&selected,&reports);
    let next=c.demand(201,n.goal).unwrap();
    assert!(c.allows_product(201,next,1,500));
}

#[test]
fn ap071_single_spare_actor_has_a_field_duty_even_during_exact_front(){
    let f=Facts{scope:full(),economy_stable:true,existing_line:1,offensive_target:Some(943),
        offensive_size:6,readiness_size:None,..base()};
    let rows=choose(f,&[]);
    assert!(rows.iter().any(|n|n.goal==Goal::Attack(943)&&n.threshold==6));
    assert!(rows.iter().any(|n|n.goal==Goal::Muster&&n.threshold==1&&n.max_new==0));
    assert!(!choose(Facts{emergency:true,..f},&[]).iter().any(|n|n.goal==Goal::Muster));
    assert!(!choose(Facts{recovery:true,..f},&[]).iter().any(|n|n.goal==Goal::Muster));
}
#[test]
fn ap071_existing_stock_does_not_use_purchase_cap_as_deployment_cap(){
    let f=Facts{scope:full(),economy_stable:true,existing_line:23,readiness_size:None,..base()};
    assert!(choose(f,&[]).iter().any(|n|n.goal==Goal::Muster&&n.threshold==23&&n.max_new==0));
}

#[test]
fn ap071_quiet_garrison_purchases_require_exact_native_shortage_witness(){
    let f=Facts{garrison:Some((33,3)),garrison_purchase:true,..base()};
    assert!(choose(f,&[]).iter().any(|n|n.goal==Goal::Garrison(33)&&n.max_new==1));
    assert!(choose(Facts{garrison_purchase:false,..f},&[]).iter().any(|n|n.goal==Goal::Garrison(33)&&n.max_new==0));
    assert!(choose(Facts{scope:Scope{forces:true,..Scope::default()},..f},&[]).iter()
        .any(|n|n.goal==Goal::Garrison(33)&&n.max_new==0));
}

#[test]
fn ap082_preparing_front_and_independent_field_gap_have_separate_authorities(){
    let f=Facts{offensive_target:Some(943),offensive_preparation:true,offensive_size:6,
        existing_line:1,readiness_size:Some(3),..base()};
    let rows=choose(f,&[]);
    assert!(rows.iter().any(|r|r.goal==Goal::Attack(943)&&r.max_new==1));
    assert!(rows.iter().any(|r|r.goal==Goal::Muster&&r.threshold==3&&r.max_new==1));
    assert!(!choose(Facts{readiness_size:None,..f},&[]).iter()
        .any(|r|r.goal==Goal::Muster&&r.max_new>0));
}

#[test]
fn first_observed_heavy_air_requests_preparation_without_home_alarm(){
    let f=Facts{forecast_air:3,..base()};
    let rows=choose(f,&[]);
    let aa=rows.iter().find(|n|n.goal==Goal::AirDefense).unwrap();
    assert_eq!((aa.threshold,aa.max_new,aa.priority),(3,1,115));
    assert!(!rows.iter().any(|n|n.goal==Goal::Defense));
    let alarm=choose(Facts{emergency:true,home_raiders:1,..f},&[]);
    assert_eq!(alarm.iter().find(|n|n.goal==Goal::AirDefense).unwrap().max_new,0);
    assert!(alarm.iter().any(|n|n.goal==Goal::Defense));
}
#[test]
fn forecast_and_actual_air_do_not_double_count(){
    let f=Facts{forecast_air:3,air_threats:1,home_raiders:1,..base()};
    let rows=choose(f,&[]);
    let aa=rows.iter().find(|n|n.goal==Goal::AirDefense).unwrap();
    assert_eq!((aa.threshold,aa.max_new,aa.priority),(3,2,117));
    assert!(!rows.iter().any(|n|n.goal==Goal::Defense));
    let f=Facts{home_raiders:4,air_threats:4,..f};
    assert_eq!(choose(f,&[]).iter().find(|n|n.goal==Goal::AirDefense).unwrap().threshold,4);
}
#[test]
fn prediction_respects_scope_and_ground_recovery(){
    let f=Facts{forecast_air:3,forecast_ground:2,..base()};
    let ground=choose(f,&[]).into_iter().find(|n|n.goal==Goal::Defense).unwrap();
    assert_eq!((ground.threshold,ground.max_new,ground.priority),(2,1,113));
    let f=Facts{recovery:true,..f};
    assert!(!choose(f,&[]).iter().any(|n|n.goal==Goal::Defense));
    let f=Facts{scope:Scope::default(),..f};
    assert!(!choose(f,&[]).iter().any(|n|matches!(n.goal,Goal::Defense|Goal::AirDefense)));
}

#[test]
fn forecast_readiness_can_recall_reserve_but_not_active_support_or_survey(){
    let aa=choose(Facts{forecast_air:3,..base()},&[]).into_iter().find(|n|n.goal==Goal::AirDefense).unwrap();
    let mut donor=reserve();assert!(recall_allowed(donor,aa));
    donor.goal=Goal::SupportFront(1);assert!(!recall_allowed(donor,aa));
    donor.goal=Goal::Survey;assert!(!recall_allowed(donor,aa));
    let aa=choose(Facts{home_raiders:1,air_threats:1,..base()},&[]).into_iter().find(|n|n.goal==Goal::AirDefense).unwrap();
    donor.goal=Goal::SupportFront(1);assert!(recall_allowed(donor,aa));
}

#[test]
fn ap108_same_muster_quote_flip_preserves_exact_lease_task_and_review() {
    use crate::assignment::{Book,Spec,ReviewScope};
    use crate::contracts::EndReason;
    let mut c=Council::new(32);
    let n=need(Goal::Muster,Capability::LineCombat,Area::Field,
        Purpose::ImmediateTask,16,1,87,None,true);
    let mut ledger=DemandBook::new(32);
    let mut duties=Book::default();
    let no_selection=BTreeMap::new();
    c.reconcile_portfolio(24945,full(),&[proposal(n,15,vec![ready(1,600)])],
        6000,&[],&BTreeMap::new(),&no_selection,&BTreeMap::new());
    let d=c.demand(24945,n.goal).unwrap();
    let lease=ledger.reserve_stock(24945,c.mandates(),d,2287,n.key,true).unwrap();
    let spec=Spec{lease,goal:n.goal,deadline:None,threshold:16};
    duties.sync(24945,[spec],true);
    let task=duties.get(2287).unwrap().id;
    let mission=duties.get(2287).unwrap().mission;
    assert!(duties.conclude(24945,2287,task,EndReason::TargetChanged,ReviewScope::Actor));
    let notice=duties.get(2287).unwrap().pending_review().unwrap();
    for (now,max_new,stock) in [(24960,0,16),(24975,1,16),(24990,0,15),(25005,1,16),(25020,0,16)] {
        let p=proposal(Need{max_new,..n},stock,vec![ready(1,600)]);
        assert!(c.reconcile_portfolio(now,full(),&[p],6000,&[],&BTreeMap::new(),
            &no_selection,&BTreeMap::new()).is_empty());
        assert_eq!(c.demand(now,n.goal),Some(d));
        assert_eq!(c.records().next().unwrap().need.max_new,max_new);
        ledger.reconcile_mandates(now,c.mandates());
        assert_eq!(ledger.stock_lease(2287),Some(lease));
        assert!(duties.sync(now,[spec],true).is_empty());
        let duty=duties.get(2287).unwrap();
        assert_eq!((duty.id,duty.mission,duty.pending_review()),(task,mission,Some(notice)));
        assert!(!c.allows_product(now,d,1,600));
    }
}

#[test]
fn ap108_purchase_pause_is_fail_closed_and_never_refunds_usage_or_paid_work() {
    use crate::demand::{Attempt,PurchaseOutcome,DecisionEvent};
    let mut c=Council::new(32);
    let n=need(Goal::Muster,Capability::LineCombat,Area::Field,
        Purpose::ImmediateTask,16,1,87,None,true);
    let selected=BTreeMap::from([(n.goal,1)]);
    let p=proposal(n,1,vec![ready(1,600)]);
    c.reconcile_portfolio(0,full(),&[p.clone()],6000,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let d=c.demand(0,n.goal).unwrap();
    let mut ledger=DemandBook::new(32);
    let lease=ledger.reserve_stock(0,c.mandates(),d,2287,n.key,true).unwrap();
    let usable=BTreeSet::from([2287]);
    let mut budget=Budget{free:6000,committed:0,income:None};
    // Even an incorrectly retained selected product cannot spend at max_new=0.
    let zero=proposal(Need{max_new:0,..n},1,vec![ready(1,600)]);
    assert!(c.reconcile_portfolio(1,full(),&[zero.clone()],6000,&[],&BTreeMap::new(),
        &selected,&BTreeMap::new()).is_empty());
    assert_eq!(c.mandates().requirement(1,d).unwrap().production,None);
    assert!(!c.allows_product(1,d,1,600));
    assert_eq!(ledger.propose_purchase(1,c.mandates(),d,&usable,n.key,600,true,&mut budget),Err(DemandError::Unauthorized));
    assert_eq!(ledger.approved_usage(d),(0,0));
    // The exact old unused ceiling can be used once upon a fresh qualified choice.
    assert!(c.reconcile_portfolio(2,full(),&[p.clone()],6000,&[],&BTreeMap::new(),
        &selected,&BTreeMap::new()).is_empty());
    assert!(c.allows_product(2,d,1,600));
    let id=ledger.propose_purchase(2,c.mandates(),d,&usable,n.key,600,true,&mut budget).unwrap();
    let attempt=Attempt{id:1,issued_at:2};
    ledger.admit(2,id,attempt).unwrap();
    ledger.executed(2,id,attempt).unwrap();
    let usage=BTreeMap::from([(d.decision,ledger.approved_usage(d))]);
    assert!(c.reconcile_portfolio(3,full(),&[zero],6000,&[],&usage,
        &BTreeMap::new(),&BTreeMap::new()).is_empty());
    ledger.reconcile_mandates(3,c.mandates());
    assert_eq!(ledger.stock_lease(2287),Some(lease));
    assert_eq!(ledger.approved_usage(d),(1,600));
    assert_eq!(ledger.progress(3,c.mandates(),d,&usable).unwrap().pending,1);
    assert_eq!(ledger.finish(4,id,Some(attempt),PurchaseOutcome::Delivered(77)).unwrap().origin,d);
    // No fresh same-demand L2 gap report => no new allowance or reset.
    assert!(c.reconcile_portfolio(5,full(),&[p],6000,&[],&usage,&selected,&BTreeMap::new()).is_empty());
    assert_eq!(ledger.approved_usage(d),(1,600));
    assert_eq!(ledger.propose_purchase(5,c.mandates(),d,&usable,n.key,600,true,&mut budget),Err(DemandError::AllowanceExceeded));
    assert_eq!(c.mandates().history().entries().filter(|e|
        matches!(&e.event,DecisionEvent::PurchaseAvailability{demand,..} if *demand==d)).count(),4);
}

#[test]
fn ap108_actual_grant_revises_but_never_slides_live_deadline_or_replays_old_rights() {
    let mut c=Council::new(32);
    let n=Need{window:Some(300),..reserve()};
    let selected=BTreeMap::from([(n.goal,1)]);
    let p=proposal(n,0,vec![ready(1,500)]);
    c.reconcile_portfolio(0,full(),&[p.clone()],5000,&[],&BTreeMap::new(),
        &BTreeMap::new(),&BTreeMap::new());
    let prior=c.demand(0,n.goal).unwrap();
    c.reconcile_portfolio(100,full(),&[p.clone()],5000,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let d=c.demand(100,n.goal).unwrap();
    assert_ne!(d,prior);
    assert_eq!(c.mandates().requirement(100,d).unwrap().deadline,Some(300));
    assert!(c.mandates().stock_continues(100,prior,d));
    assert!(!c.allows_product(100,prior,1,500));
    let usage=BTreeMap::from([(d.decision,(1,500))]);
    // Product takes 120 ticks; only 110 remain. A fresh gap does not extend time.
    let reports=BTreeMap::from([(n.goal,ap069_supply(d,n,190,1,0,0,0))]);
    assert!(c.reconcile_portfolio(190,full(),&[p.clone()],5000,&[],&usage,&selected,&reports).is_empty());
    assert!(!c.allows_product(190,d,1,500));
    let zero=proposal(Need{max_new:0,..n},1,vec![ready(1,500)]);
    c.reconcile_portfolio(300,full(),&[zero],5000,&[],&usage,&selected,&BTreeMap::new());
    assert!(c.demand(300,n.goal).is_none());
    assert!(c.reconcile_portfolio(301,full(),&[p],5000,&[],&usage,&selected,&BTreeMap::new()).is_empty());
    assert!(c.demand(301,n.goal).is_none());
}

#[test]
fn ap108_real_qualification_and_scope_changes_retire_the_old_binding() {
    let mut c=Council::new(32);
    let n=need(Goal::Muster,Capability::LineCombat,Area::Field,
        Purpose::ImmediateTask,16,0,87,None,true);
    let p=proposal(n,16,vec![]);
    c.reconcile_portfolio(0,full(),&[p.clone()],5000,&[],&BTreeMap::new(),&BTreeMap::new(),&BTreeMap::new());
    let d=c.demand(0,n.goal).unwrap();
    let mut ledger=DemandBook::new(32);
    ledger.reserve_stock(0,c.mandates(),d,2287,n.key,true).unwrap();
    let up=proposal(Need{threshold:18,..n},16,vec![]);
    assert_eq!(c.reconcile_portfolio(1,full(),&[up.clone()],5000,&[],&BTreeMap::new(),
        &BTreeMap::new(),&BTreeMap::new()).len(),1);
    let next=c.demand(1,n.goal).unwrap();
    assert_ne!(next,d);
    assert!(c.mandates().requirement(1,d).is_none());
    ledger.reconcile_mandates(1,c.mandates());
    assert!(ledger.stock_lease(2287).is_none());
    ledger.reserve_stock(1,c.mandates(),next,2287,n.key,true).unwrap();
    assert_eq!(c.reconcile_portfolio(2,Scope{forces:false,..full()},&[up],5000,&[],&BTreeMap::new(),
        &BTreeMap::new(),&BTreeMap::new()).len(),1);
    assert!(c.demand(2,n.goal).is_none());
    ledger.reconcile_mandates(2,c.mandates());
    assert!(ledger.stock_lease(2287).is_none());
}

#[test]
fn ap108_unready_or_changed_exact_product_cannot_spend_the_old_ceiling() {
    let mut c=Council::new(32);
    let n=reserve();
    let p=proposal(n,0,vec![ready(1,500),ready(2,550)]);
    let first=BTreeMap::from([(n.goal,1)]);
    c.reconcile_portfolio(0,full(),&[p.clone()],5000,&[],&BTreeMap::new(),&first,&BTreeMap::new());
    let old=c.demand(0,n.goal).unwrap();
    let blocked=proposal(n,0,vec![Product{readiness:Readiness::Prerequisites,..ready(2,550)}]);
    let second=BTreeMap::from([(n.goal,2)]);
    assert!(c.reconcile_portfolio(1,full(),&[blocked],5000,&[],&BTreeMap::new(),&second,&BTreeMap::new()).is_empty());
    assert_eq!(c.mandates().requirement(1,old).unwrap().production,None);
    assert!(!c.allows_product(1,old,1,500));
    assert!(!c.allows_product(1,old,2,550));
    let mut ledger=DemandBook::new(16);
    let mut budget=Budget{free:5000,committed:0,income:None};
    assert_eq!(ledger.propose_purchase(1,c.mandates(),old,&BTreeSet::new(),n.key,500,true,&mut budget),Err(DemandError::Unauthorized));
    assert_eq!(c.reconcile_portfolio(2,full(),&[p],5000,&[],&BTreeMap::new(),&second,&BTreeMap::new()).len(),1);
    let next=c.demand(2,n.goal).unwrap();
    assert_ne!(next,old);
    assert!(c.mandates().requirement(2,old).is_none());
    assert!(!c.allows_product(2,next,1,500));
    assert!(c.allows_product(2,next,2,550));
}

#[test]
fn ap109_capacity_muster_is_one_increment_with_or_without_a_stock_front(){
    let f=Facts{existing_line:27,capacity_muster:Some(CapacityMuster{threshold:28,purchase:true}),..base()};
    for f in [f,Facts{offensive_target:Some(868),offensive_size:4,..f}]{
        let rows=choose(f,&[]);
        let muster=rows.iter().find(|n|n.goal==Goal::Muster).unwrap();
        assert_eq!((muster.threshold,muster.max_new),(28,1));
        assert_eq!(rows.iter().filter(|n|n.goal==Goal::Muster).count(),1);
        let waiting=Facts{capacity_muster:Some(CapacityMuster{threshold:28,purchase:false}),..f};
        assert!(choose(waiting,&[]).iter().any(|n|n.goal==Goal::Muster&&n.threshold==28&&n.max_new==0));
    }
    // Arbitrary force quotas, missing authority, emergency and recovery
    // cannot use this path. No new movement from a production-only scope.
    for f in [Facts{capacity_muster:Some(CapacityMuster{threshold:80,purchase:true}),..f},
        Facts{scope:Scope{production:false,..full()},..f},Facts{scope:Scope{forces:false,..full()},..f},
        Facts{emergency:true,..f},Facts{recovery:true,..f},Facts{field_only:true,..f}]{
        assert!(!choose(f,&[]).iter().any(|n|n.goal==Goal::Muster&&n.max_new>0));
    }
}

#[test]
fn ap109_pending_increment_preserves_duty_and_requires_real_delivery_before_next(){
    use crate::demand::{Attempt,PurchaseOutcome};
    let f=Facts{existing_line:27,capacity_muster:Some(CapacityMuster{threshold:28,purchase:true}),..base()};
    let muster=|facts:Facts|choose(facts,&[]).into_iter().find(|n|n.goal==Goal::Muster).unwrap();
    let n=muster(f);
    let p=proposal(n,27,vec![ready(1,700)]);
    let selected=BTreeMap::from([(n.goal,1)]);
    let mut c=Council::new(32);
    c.reconcile_portfolio(0,full(),&[p],26309,&[],&BTreeMap::new(),&selected,&BTreeMap::new());
    let d=c.demand(0,n.goal).unwrap();
    let mut ledger=DemandBook::new(64);
    let usable=BTreeSet::from_iter(1..=27);
    for &actor in &usable{ledger.reserve_stock(0,c.mandates(),d,actor,n.key,true).unwrap();}
    let lease=ledger.stock_lease(1).unwrap();
    let mut budget=Budget{free:26309,committed:0,income:Some(2760)};
    let id=ledger.propose_purchase(0,c.mandates(),d,&usable,n.key,700,true,&mut budget).unwrap();
    let attempt=Attempt{id:1,issued_at:0};
    ledger.admit(0,id,attempt).unwrap();
    ledger.executed(0,id,attempt).unwrap();
    let waiting=muster(Facts{capacity_muster:Some(CapacityMuster{threshold:28,purchase:false}),..f});
    assert_eq!(waiting.threshold,n.threshold);
    let usage=BTreeMap::from([(d.decision,ledger.approved_usage(d))]);
    let progress=ledger.progress(30,c.mandates(),d,&usable).unwrap();
    let report=SupplyReport{demand:d,key:n.key,observed_at:30,progress,external:0};
    assert!(c.reconcile_portfolio(30,full(),&[proposal(waiting,27,vec![])],25609,&[],&usage,
        &BTreeMap::new(),&BTreeMap::from([(n.goal,report)])).is_empty());
    ledger.reconcile_mandates(30,c.mandates());
    assert_eq!(ledger.stock_lease(1),Some(lease));
    assert_eq!(ledger.approved_usage(d),(1,700));
    assert_eq!(ledger.propose_purchase(30,c.mandates(),d,&usable,n.key,700,true,&mut budget),Err(DemandError::Unauthorized));
    assert!(ledger.finish(120,id,Some(attempt),PurchaseOutcome::Delivered(28)).is_ok());
    ledger.reserve_stock(120,c.mandates(),d,28,n.key,true).unwrap();
    let fulfilled=muster(Facts{existing_line:28,capacity_muster:None,..f});
    assert_eq!((fulfilled.threshold,fulfilled.max_new),(28,0));
    assert!(c.reconcile_portfolio(120,full(),&[proposal(fulfilled,28,vec![])],25609,&[],&usage,
        &BTreeMap::new(),&BTreeMap::new()).is_empty());
    assert_eq!(c.demand(120,n.goal),Some(d));
    let next=muster(Facts{existing_line:28,capacity_muster:Some(CapacityMuster{threshold:29,purchase:true}),..f});
    assert_eq!((next.threshold,next.max_new),(29,1));
    c.reconcile_portfolio(240,full(),&[proposal(next,28,vec![ready(1,700)])],25609,&[],&usage,&selected,&BTreeMap::new());
    assert_ne!(c.demand(240,n.goal),Some(d));
    assert!(!c.allows_product(240,d,1,700));
}

#[test]
fn ap117_l1_quotes_only_semantically_compatible_delta(){
    let mut c=Council::new(32);let s=full();
    let n=need(Goal::Muster,Capability::LineCombat,Area::Field,Purpose::ImmediateTask,5,0,87,None,true);
    c.reconcile(1,s,&[proposal(n,5,vec![])],0);
    let a=c.demand(1,n.goal).unwrap();
    c.reconcile(2,s,&[proposal(Need{threshold:6,..n},6,vec![])],0);
    let b=c.demand(2,n.goal).unwrap();
    let q=c.mandates().quota_work(2,a,b).unwrap();
    assert_eq!((q.common,q.delta),(5,1));
    assert!(c.mandates().requirement(2,a).is_none());
    c.reconcile(3,s,&[proposal(Need{threshold:7,priority:100,..n},7,vec![])],0);
    let d=c.demand(3,n.goal).unwrap();
    assert!(c.mandates().quota_work(3,b,d).is_none());
    assert!(c.mandates().quota_work(3,a,d).is_none());
}

#[test]
fn ap118_capacity_not_four_and_expansion_coexists_with_pressure(){
    let f=Facts{expand:true,existing_line:14,offensive_target:Some(42),offensive_size:5,
        garrison:Some((33,10)),..base()};
    let goals=choose(f,&[]);
    assert!(goals.iter().any(|n|n.goal==Goal::Attack(42)));
    assert!(goals.iter().any(|n|n.goal==Goal::Expansion&&n.max_new==1));
    assert!(goals.iter().any(|n|n.goal==Goal::Garrison(33)&&n.threshold==10));
    let holding=choose(Facts{yard_maker:true,..f},&[]);
    assert!(holding.iter().any(|n|n.goal==Goal::Expansion&&n.max_new==0));
    let bay=choose(Facts{expansion_bay:true,mining_stalled:true,active_miners:2,..f},&[]);
    assert!(bay.iter().any(|n|n.goal==Goal::Foundation(Capability::Refinery)&&n.threshold==2&&n.max_new==1));
}

#[test]
fn ap119_secondary_worker_requires_explicit_safe_berth(){
    let f=Facts{expansion_worker:true,mining_stalled:true,miner_growth_ready:false,
        mining_capacity:None,refinery_pressure:false,..base()};
    let n=choose(f,&[]).into_iter().find(|n|n.goal==Goal::Foundation(Capability::Harvester)).unwrap();
    assert_eq!(n.threshold,f.active_miners+1);
    assert_eq!(n.max_new,1);
    let blocked=choose(Facts{emergency:true,..f},&[]);
    assert!(!blocked.iter().any(|n|n.goal==Goal::Foundation(Capability::Harvester)&&n.max_new>0));
}

#[test]
fn ap120_reserve_service_uses_real_stock_only(){
    let service=Asset{kind:AssetKind::ReserveService,own_net:None,..oil(7,0,true,true)};
    let relevant=|n:&Need|matches!(n.goal,Goal::Capture(7)|Goal::SurveyAsset(7)|Goal::Contest(7));
    assert!(!choose(base(),&[service]).iter().any(relevant));
    let facts=Facts{existing_engineers:1,..base()};
    assert!(choose(facts,&[service]).iter().any(|n|n.goal==Goal::Capture(7)&&n.max_new==0));
    assert!(!choose(facts,&[Asset{risk_known_acceptable:false,..service}]).iter().any(relevant));
    assert_eq!(capture_stock_need(7).max_new,0);
}
