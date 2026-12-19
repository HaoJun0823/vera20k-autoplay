//! AP044: economic control and opportunity comparisons. No native objects,
//! wallet, order permission, persistent scheduler, or assumed enemy income.
use crate::ActorId;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Protection {
    pub site:ActorId,
    /// Replacement/capability proxy, not money collected or saved.
    pub capital:u64,
    /// Conditional future rule-defined receipts; never already paid startup.
    pub future_receipts:u64,
    pub critical:bool,
    pub threats:u32,
    pub aimed:bool,
    pub available:u32,
    pub distance:u32,
}
impl Protection {
    pub fn count(self)->u32 {
        self.threats.min(self.available).min(3)
    }
    pub fn score(self)->Option<u64> {
        if self.count()==0{return None;}
        let value=self.capital.saturating_add(self.future_receipts).max(1);
        // Prioritize an actual endangered income channel; avoid reserving
        // a garrison per owned asset or granting phantom replacement units.
        let urgency=1+u64::from(self.aimed)+u64::from(self.critical);
        Some(value.saturating_mul(urgency).saturating_mul(1024)
            / (32+u64::from(self.distance)*4+u64::from(self.count())*16))
    }
}
pub fn protection(offers:&[Protection])->Option<Protection>{
    offers.iter().copied().filter_map(|o|o.score().map(|score|(score,o)))
        .max_by_key(|(score,o)|(*score,std::cmp::Reverse(o.site))).map(|(_,o)|o)
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Pressure {
    pub target:ActorId,
    pub value:u64,
    /// Cash contest urgency, conditional on current nearby capturable prize.
    pub contested_receipts:u64,
    pub distance:u32,
    pub cost:u64,
    pub committed:bool,
    pub qualified:bool,
}
impl Pressure {
    pub fn score(self)->Option<u64>{
        if !self.qualified{return None;}
        let benefit=self.value.saturating_add(self.contested_receipts).max(1);
        let friction=32+u64::from(self.distance)*8+self.cost.min(u64::MAX/2)/4;
        let base=benefit.saturating_mul(1024)/friction;
        Some(base.saturating_add(if self.committed{base/4+1}else{0}))
    }
}
pub fn pressure(offers:&[Pressure])->Option<Pressure>{
    offers.iter().copied().filter_map(|o|o.score().map(|score|(score,o)))
        .max_by_key(|(score,o)|(*score,std::cmp::Reverse(o.target))).map(|(_,o)|o)
}

/// Distinguish the two native parasite uses without object names. Rule
/// compatibility, native reach and actual safety are separately verified.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum PressureMethod { ScoutBite, InfantryIntercept, VehicleParasite, ReadyFire }
pub fn pressure_method(scout:bool,parasite:bool,infantry:bool,engineer:bool,
    miner:bool,contested_prize:bool)->Option<PressureMethod>{
    use PressureMethod::*;
    if infantry&&(engineer||scout&&contested_prize){
        if parasite{return scout.then_some(ScoutBite);}
        return Some(InfantryIntercept);
    }
    if miner&&!infantry&&!scout{
        return Some(if parasite{VehicleParasite}else{ReadyFire});
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn no_threat_no_garrison_and_no_stock_no_promise(){
        let p=Protection{site:1,capital:1000,future_receipts:500,critical:true,
            threats:0,aimed:false,available:4,distance:4};
        assert_eq!(p.score(),None);
        assert_eq!(Protection{threats:2,available:0,..p}.score(),None);
        assert_eq!(Protection{threats:8,available:2,..p}.count(),2);
    }
    #[test] fn last_income_beats_equal_unthreatened_or_less_urgent_capital(){
        let p=Protection{site:1,capital:500,future_receipts:500,critical:true,
            threats:1,aimed:true,available:1,distance:4};
        let q=Protection{site:2,critical:false,aimed:false,..p};
        assert_eq!(protection(&[q,p]),Some(p));
    }
    #[test] fn distant_paid_opportunity_does_not_displace_safe_immediate_stock(){
        let p=Pressure{target:1,value:1000,contested_receipts:0,distance:4,cost:0,committed:false,qualified:true};
        let q=Pressure{target:2,distance:24,cost:600,..p};
        assert_eq!(pressure(&[q,p]),Some(p));
        assert_eq!(pressure(&[Pressure{qualified:false,..p},q]),Some(q));
    }
    #[test] fn scout_and_vehicle_parasites_do_not_inherit_each_others_roles(){
        use PressureMethod::*;
        assert_eq!(pressure_method(true,true,true,true,false,true),Some(ScoutBite));
        assert_eq!(pressure_method(true,true,true,false,false,true),Some(ScoutBite));
        assert_eq!(pressure_method(true,true,false,false,true,false),None);
        assert_eq!(pressure_method(false,true,true,true,false,true),None);
        assert_eq!(pressure_method(false,true,false,false,true,false),Some(VehicleParasite));
        assert_eq!(pressure_method(false,false,false,false,true,false),Some(ReadyFire));
        assert_eq!(pressure_method(false,false,true,false,false,true),None);
    }
    #[test] fn oil_race_has_counterfactual_not_wallet_value(){
        let p=Pressure{target:1,value:300,contested_receipts:0,distance:5,cost:0,committed:false,qualified:true};
        let q=Pressure{target:2,contested_receipts:1000,..p};
        assert_eq!(pressure(&[p,q]),Some(q));
    }
}

/// AP050 stock-only economic protection. Compatibility, reachable post and
/// travel come from the host; each row is only one actual response to an
/// observed contact, not a damage or rescue guarantee.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct GuardOffer {
    pub site:ActorId,pub actor:ActorId,pub contact:ActorId,
    pub travel:u64,pub horizon:u64,pub incumbent:bool,pub ready:bool,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct GuardChoice {pub site:ActorId,pub actor:ActorId,pub contact:ActorId,pub score:u64}
pub fn allocate_protection(subjects:&[Protection],offers:&[GuardOffer],
    reserved:&std::collections::BTreeSet<ActorId>,limit:usize)->Vec<GuardChoice>{
    use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet}};
    let subjects:BTreeMap<_,_>=subjects.iter().take(24).map(|p|(p.site,*p)).collect();
    let mut used=reserved.clone();let mut contacts=BTreeSet::new();
    let mut counts=BTreeMap::<ActorId,u32>::new();let mut out=Vec::new();
    for _ in 0..limit.min(12){
        let best=offers.iter().take(24*12*12).filter(|o|!used.contains(&o.actor)&&!contacts.contains(&o.contact))
            .filter_map(|o|{
                let p=subjects.get(&o.site)?;
                let n=counts.get(&o.site).copied().unwrap_or(0);
                if n>=p.count()||o.travel>=o.horizon{return None;}
                let value=p.capital.saturating_add(p.future_receipts).max(1);
                let urgency=1+u64::from(p.aimed)+u64::from(p.critical);
                // Earlier arrival, actual readiness and diminishing
                // additional seats, not a fixed "three for every oil".
                let friction=32u64.saturating_add(o.travel/4).saturating_add(u64::from(n)*32);
                let score=value.saturating_mul(urgency).saturating_mul(1024)/friction;
                let score=score.saturating_add(if o.ready{score/4}else{0});
                let weighted=score.saturating_add(if o.incumbent{score/8}else{0});
                (score>0).then_some(((weighted,score,Reverse(o.travel),Reverse(o.site),Reverse(o.actor),Reverse(o.contact)),
                    GuardChoice{site:o.site,actor:o.actor,contact:o.contact,score}))
            }).max_by_key(|(rank,_)|*rank);
        let Some((_,g))=best else{break;};
        used.insert(g.actor);contacts.insert(g.contact);*counts.entry(g.site).or_default()+=1;out.push(g);
    }
    out
}
#[cfg(test)]
mod protection_joint_tests{
    use super::*;
    use std::collections::BTreeSet;
    fn p(site:u64,critical:bool)->Protection{
        Protection{site,capital:1000,future_receipts:500,critical,threats:2,aimed:true,available:3,distance:1}
    }
    fn o(site:u64,actor:u64,contact:u64,travel:u64)->GuardOffer{
        GuardOffer{site,actor,contact,travel,horizon:180,incumbent:false,ready:travel==0}
    }
    #[test]fn one_threat_and_one_actor_not_three_asset_claims(){
        let q=allocate_protection(&[p(1,false),p(2,true)],&[o(1,3,9,0),o(2,3,9,0),o(1,4,9,0),o(1,5,10,20)],&BTreeSet::new(),6);
        assert_eq!(q.len(),2);assert_eq!(q[0].site,2);assert_eq!(q[1].actor,5);
    }
    #[test]fn timely_exact_candidates_only(){
        let q=allocate_protection(&[p(1,true),p(2,false)],&[o(1,3,8,180),o(2,3,9,1),o(1,4,8,0)],&BTreeSet::from([4]),6);
        assert_eq!(q.len(),1);assert_eq!(q[0].site,2);
    }
}
