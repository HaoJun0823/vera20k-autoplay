use super::*;
use crate::demand::{DecisionCause,PurchaseAllowance,Purpose,Requirement};
fn wallet()->Budget{Budget{free:1000,committed:0,income:None}}
fn req(key:u8)->Requirement<u8>{Requirement{slot:0,key,threshold:2,deadline:None,
    purpose:Purpose::Economy,production:Some(PurchaseAllowance{quantity:2,total_cost:1000})}}
fn setup()->(Mandates<u8>,DemandRef,Broker<u8,u8,u8>){
    let mut m=Mandates::new(64);
    let d=DemandRef{decision:m.publish(0,DecisionCause::StrategicChoice,&[req(1)]).unwrap(),slot:0};
    (m,d,Broker::new(64))
}
fn q(product:u8,line:u8)->Quote<u8,u8>{Quote{product,line,producer:5,cost:500}}
fn a(id:u64,tick:u64)->Attempt{Attempt{id,issued_at:tick}}
#[test]
fn one_authority_one_wallet_even_across_distinct_demands(){
    let (mut m,d,mut b)=setup();
    let d2=DemandRef{decision:m.publish(0,DecisionCause::StrategicChoice,&[req(2)]).unwrap(),slot:0};
    let free=BTreeSet::new();let mut w=wallet();
    let id=b.propose(10,&m,d,&free,1,q(2,1),true,0,&mut w).unwrap();
    assert_eq!(b.proposal(10,2),Some(id));
    assert_eq!(b.propose(10,&m,d2,&free,2,q(3,1),true,0,&mut w),Err(Error::AlreadyReserved));
    let id2=b.propose(10,&m,d2,&free,2,q(3,2),true,0,&mut w).unwrap();
    assert_ne!(id,id2);assert_eq!(w.free,0);
    assert_eq!(b.propose(10,&m,d,&free,1,q(4,3),true,0,&mut w),Err(Error::NoFunds));
}
#[test]
fn external_held_product_never_a_stock_lease_or_extra_purchase(){
    let (m,d,mut b)=setup();let mut w=wallet();let free=BTreeSet::from([7]);
    b.reserve_stock(0,&m,d,7,1,true).unwrap();
    assert_eq!(b.propose(10,&m,d,&free,1,q(1,1),true,1,&mut w),Err(Error::NotNeeded));
    assert_eq!(b.book().progress(10,&m,d,&free).unwrap().usable,1);
    assert_eq!(w, wallet());
}
#[test]
fn only_exact_execution_and_exact_actor_can_settle(){
    let (m,d,mut b)=setup();let mut w=wallet();let free=BTreeSet::new();
    let id=b.propose(10,&m,d,&free,1,q(1,1),true,0,&mut w).unwrap();
    assert_eq!(b.admit(10,id,a(1,9)),Err(Error::WrongReceipt));
    b.admit(10,id,a(1,10)).unwrap();
    assert_eq!(b.execute(11,a(1,9),Effect::Applied(Some(7))),Err(Error::WrongReceipt));
    b.execute(11,a(1,10),Effect::Applied(Some(7))).unwrap();
    assert_eq!(b.observe_delivery(12,id,8,Delivery::Present),Err(Error::WrongReceipt));
    assert_eq!(b.observe_delivery(12,id,7,Delivery::Held),Ok(false));
    assert!(b.line_pending(1));assert!(b.product_pending(7));
    assert_eq!(b.book().progress(12,&m,d,&free).unwrap().usable,0);
    assert_eq!(b.observe_delivery(13,id,7,Delivery::Present),Ok(true));
    assert!(!b.line_pending(1));assert_eq!(b.book().stock_lease(7),None);
    assert_eq!(b.execute(14,a(1,10),Effect::Applied(Some(7))),Err(Error::WrongReceipt));
}
#[test]
fn refuse_or_missing_id_never_refills_allowance(){
    let (m,d,mut b)=setup();let mut w=wallet();let free=BTreeSet::new();
    let id=b.propose(10,&m,d,&free,1,q(1,1),true,0,&mut w).unwrap();
    b.refuse_proposal(10,id).unwrap();
    let id=b.propose(11,&m,d,&free,1,q(1,1),true,0,&mut w).unwrap();
    b.admit(11,id,a(1,11)).unwrap();b.execute(12,a(1,11),Effect::Applied(None)).unwrap();
    let mut w=wallet();
    assert!(!b.line_pending(1));
    assert_eq!(b.propose(13,&m,d,&free,1,q(1,1),true,0,&mut w),Err(Error::AllowanceExceeded));
}
#[test]
fn revoked_purchase_transfers_only_after_execution_and_keeps_origin(){
    let (mut m,d,mut b)=setup();let mut w=wallet();let free=BTreeSet::new();
    let id=b.propose(10,&m,d,&free,1,q(1,1),true,0,&mut w).unwrap();
    b.admit(10,id,a(1,10)).unwrap();
    let next=DemandRef{decision:m.revise(11,d.decision,DecisionCause::ChangedEvidence,&[req(1)]).unwrap(),slot:0};
    b.reconcile_mandates(11,&m);
    assert_eq!(b.transfer(11,&m,id,next,&free,true),Err(Error::WrongState));
    b.execute(12,a(1,10),Effect::Applied(Some(7))).unwrap();
    b.transfer(12,&m,id,next,&free,true).unwrap();
    let p=b.book().purchase(id).unwrap();
    assert_eq!(p.origin,d);assert_eq!(p.beneficiary,next);assert_eq!(p.quoted_cost,500);
    assert_eq!(b.book().approved_usage(next),(0,0));
    assert!(b.observe_delivery(13,id,7,Delivery::Present).unwrap());
    assert!(b.book().purchase(id).is_none());
}
#[test]
fn unconfirmed_receipts_expire_but_held_products_do_not(){
    let (m,d,mut b)=setup();let mut w=wallet();let free=BTreeSet::new();
    let x=b.propose(1,&m,d,&free,1,q(1,1),true,0,&mut w).unwrap();
    b.expire_receipts(31,30,120);assert!(b.ticket(x).is_none());
    let y=b.propose(32,&m,d,&free,1,q(2,2),true,0,&mut w).unwrap();
    b.admit(32,y,a(1,32)).unwrap();b.execute(33,a(1,32),Effect::Applied(Some(9))).unwrap();
    b.expire_receipts(100000,30,120);assert!(b.ticket(y).is_some());
    assert_eq!(b.observe_delivery(100000,y,9,Delivery::Unknown),Ok(true));
    assert!(!b.product_pending(9));
}
#[test]
fn exact_actor_cannot_back_two_tickets(){
    let (m,d,mut b)=setup();let mut w=wallet();let free=BTreeSet::new();
    let x=b.propose(1,&m,d,&free,1,q(1,1),true,0,&mut w).unwrap();
    let y=b.propose(1,&m,d,&free,1,q(2,2),true,0,&mut w).unwrap();
    b.admit(1,x,a(1,1)).unwrap();b.admit(1,y,a(2,1)).unwrap();
    b.execute(2,a(1,1),Effect::Applied(Some(9))).unwrap();
    b.execute(2,a(2,1),Effect::Applied(Some(9))).unwrap();
    assert!(b.ticket(x).is_some());assert!(b.ticket(y).is_none());
}


#[test]
fn ap090_delivery_scope_and_late_task_receipt_stay_distinct(){
    use crate::assignment::{Book,Spec,Action,Local,Method,Receipt};
    use crate::autonomy::{Step,Risk};
    use crate::decision::Goal;
    use crate::demand::StockRelease;
    let (m,d,mut broker)=setup();
    let mut w=wallet();
    let id=broker.propose(10,&m,d,&BTreeSet::new(),1,q(1,1),true,0,&mut w).unwrap();
    broker.admit(10,id,a(1,10)).unwrap();
    broker.execute(11,a(1,10),Effect::Applied(Some(7))).unwrap();
    assert_eq!(broker.observe_delivery(12,id,7,Delivery::Held),Ok(false));
    assert!(broker.book().stock_lease(7).is_none());
    assert_eq!(broker.observe_delivery(13,id,7,Delivery::Present),Ok(true));
    assert!(broker.book().stock_lease(7).is_none());
    let lease=broker.reserve_stock(14,&m,d,7,1,true).unwrap();
    let spec=Spec{lease,goal:Goal::MobileStandby,deadline:None,threshold:1};
    let mut duties=Book::default();
    duties.sync(14,[spec],true);
    let step=Step{action:Action::Move,local_goal:Local::Standby,method:Method::Native,
        extra_cost:0,risk:Risk::Low};
    let old=duties.propose(14,7,lease,true,step).unwrap();
    assert!(broker.release_stock(15,lease,StockRelease::ScopeReleased));
    duties.sync(15,[spec],false);
    assert!(duties.get(7).is_none());
    assert!(!duties.receipt(16,old,Receipt::Queued));
    let next=broker.reserve_stock(17,&m,d,7,1,true).unwrap();
    assert_ne!(lease,next);
    duties.sync(17,[Spec{lease:next,..spec}],true);
    assert!(!duties.receipt(18,old,Receipt::Queued));
    assert!(duties.propose(18,7,next,true,step).is_some());
    assert_eq!(w.free,500);
}
