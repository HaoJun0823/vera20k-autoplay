//! Portable L0 memory of last-observed economic/public assets. Host supplies
//! observations and current visibility/ownership predicates, never hidden
//! entity lookups. Memory is not proof of current state or price.
use std::collections::BTreeMap;
use crate::decision::{Asset,AssetKind};
pub type Cell=(u16,u16);

#[derive(Debug,Default)]
pub struct AuthoredEvidence{witnessed:std::collections::BTreeSet<u64>}
impl AuthoredEvidence{
    pub fn witness(&mut self,id:u64){self.witnessed.insert(id);}
    pub fn pending(&self,id:u64)->bool{!self.witnessed.contains(&id)}
}
const MAX_AGE:u64=3600;
const CAPACITY:usize=64;

#[derive(Debug,Clone)]
pub struct Sighting{
    pub asset:Asset,pub cell:Cell,pub posts:Vec<Cell>,pub seen_at:u64,
}

#[derive(Debug,Default)]
pub struct Memory{sites:BTreeMap<u64,Sighting>}
impl Memory{
    /// The host marks remembered cells whose current visibility or owned
    /// state invalidates a memory. Current sightings, including unsafe
    /// sightings, replace rather than inherit prior safe assumptions.
    pub fn update(&mut self,now:u64,fresh:Vec<Sighting>,
        observed:impl Fn(u64,Cell)->bool)->Vec<Asset>{
        self.sites.retain(|id,s|now.saturating_sub(s.seen_at)<MAX_AGE&&!observed(*id,s.cell));
        let mut assets=Vec::new();
        for s in fresh{
            self.sites.remove(&s.asset.target);
            assets.push(s.asset);
            if !s.asset.remembered&&!s.asset.authored&&matches!(s.asset.kind,AssetKind::Income|AssetKind::ImmediateCapability|AssetKind::Recovery)
                &&s.asset.entry_candidate&&s.asset.risk_known_acceptable{
                self.sites.insert(s.asset.target,s);
            }
        }
        while self.sites.len()>CAPACITY{
            let Some(id)=self.sites.iter().min_by_key(|(id,s)|(s.seen_at,**id)).map(|(&id,_)|id)else{break;};
            self.sites.remove(&id);
        }
        for (&id,s) in &self.sites{
            if assets.iter().any(|a|a.target==id){continue;}
            assets.push(Asset{remembered:true,authored:false,entry_candidate:false,risk_known_acceptable:false,
                contestable:false,control_stock:0,denial:None,..s.asset});
        }
        assets
    }
    pub fn remembered(&self,now:u64,target:u64,observed:impl Fn(u64,Cell)->bool)->Option<&Sighting>{
        self.sites.get(&target).filter(|s|now.saturating_sub(s.seen_at)<MAX_AGE&&!observed(target,s.cell))
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::knowledge::economy::MoneyRange;
    fn sample(now:u64,safe:bool)->Sighting{
        Sighting{asset:Asset{target:7,kind:AssetKind::Income,
            own_net:Some(MoneyRange::exact(500)),denial:Some(MoneyRange::exact(1000)),
            distance:10,entry_candidate:true,risk_known_acceptable:safe,contestable:!safe,control_stock:0,remembered:false,authored:false},
            cell:(10,10),posts:vec![(9,10)],seen_at:now}
    }
    #[test]
    fn ap035_hidden_asset_retains_coordinate_not_current_risk_or_denial(){
        let mut m=Memory::default();m.update(1,vec![sample(1,true)],|_,_|true);
        let a=m.update(100,vec![],|_,_|false)[0];
        assert!(a.remembered);assert!(!a.entry_candidate);assert!(!a.risk_known_acceptable);
        assert!(a.denial.is_none());assert_eq!(m.remembered(100,7,|_,_|false).unwrap().posts,vec![(9,10)]);
        assert!(m.update(101,vec![],|_,_|true).is_empty());
    }
    #[test]
    fn ap035_new_unsafe_evidence_and_expiry_discard_old_safe_memory(){
        let mut m=Memory::default();m.update(1,vec![sample(1,true)],|_,_|true);
        m.update(2,vec![sample(2,false)],|_,_|true);
        assert!(m.update(3,vec![],|_,_|false).is_empty());
        m.update(4,vec![sample(4,true)],|_,_|true);
        assert!(m.update(3604,vec![],|_,_|false).is_empty());
    }
}

#[cfg(test)]
#[test]
fn ap060_map_prior_is_not_last_seen_and_cannot_resurrect(){
    let mut evidence=AuthoredEvidence::default();
    assert!(evidence.pending(7));evidence.witness(7);
    assert!(!evidence.pending(7));assert!(evidence.pending(8));
}
