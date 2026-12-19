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
