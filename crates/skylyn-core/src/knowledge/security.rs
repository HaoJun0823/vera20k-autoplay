//! AP089: current asset exposure and distinct local response advice.
//! No unit, target, native action or stock reservation is owned here.
use std::collections::{BTreeMap,BTreeSet};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct CaptureRisk{pub asset:u64,pub distance:u32,pub urgency:u8}
pub fn capture_risk(asset:u64,distance:u32,critical:bool)->Option<CaptureRisk>{
    let band=match distance{0..=4=>4,5..=8=>3,9..=14=>2,15..=18=>1,_=>return None};
    Some(CaptureRisk{asset,distance,urgency:band+u8::from(critical)})
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Response{pub actor:u64,pub target:u64,pub urgency:u8,pub distance:u32}
/// Cover a distinct contact first, prioritizing imminent asset exposure and
/// scarce compatible choices. A busy planned shot cannot count as coverage.
/// One additional pass for conventional (noncapture) contacts only.
pub fn distribute(rows:&[Response],ready:&[(u64,u64)],busy:&[u64],limit:usize)->BTreeMap<u64,u64>{
    let mut used:BTreeSet<_>=busy.iter().copied().collect();
    let mut coverage=BTreeMap::<u64,usize>::new();
    let mut actual=BTreeSet::new();
    for &(actor,target) in ready{
        if actual.insert(actor){used.insert(actor);*coverage.entry(target).or_default()+=1;}
    }
    let mut out=BTreeMap::new();
    let rows=&rows[..rows.len().min(576)];
    for _ in 0..limit.min(24){
        let mut scarcity=BTreeMap::<u64,BTreeSet<u64>>::new();
        for row in rows.iter().filter(|r|!used.contains(&r.actor)){
            scarcity.entry(row.target).or_default().insert(row.actor);
        }
        let chosen=rows.iter().filter(|r|!used.contains(&r.actor)
            &&coverage.get(&r.target).copied().unwrap_or(0)==0)
            .min_by_key(|r|(std::cmp::Reverse(r.urgency),scarcity[&r.target].len(),r.distance,r.actor,r.target))
            .or_else(||rows.iter().filter(|r|!used.contains(&r.actor)&&r.urgency==0
                &&coverage.get(&r.target).copied().unwrap_or(0)<2)
                .min_by_key(|r|(coverage.get(&r.target).copied().unwrap_or(0),r.distance,r.actor,r.target)));
        let Some(r)=chosen else{break;};
        used.insert(r.actor);out.insert(r.actor,r.target);*coverage.entry(r.target).or_default()+=1;
    }
    out
}
/// AP091: a visible, host-qualified watch coordinate, not a lease.
/// Count planned neighbors only for spacing, never as actual coverage.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct WatchCandidate{pub asset:u64,pub cell:(u16,u16),pub value:u8,pub distance:u32,pub assigned:u8}
pub fn watch_rank(c:WatchCandidate,neighbors:&[(u16,u16)])->Option<(u8,std::cmp::Reverse<u8>,u32,u64,(u16,u16))>{
    if c.assigned>=2||c.distance>24||neighbors.iter().any(|&(x,y)|
        x.abs_diff(c.cell.0).max(y.abs_diff(c.cell.1))<4){return None;}
    Some((c.assigned,std::cmp::Reverse(c.value),c.distance,c.asset,c.cell))
}
/// An ordinary survey stock may contribute at most half its actual
/// detectors, capped at two. A sole scout keeps its original survey duty.
pub fn detector_quota(survey_detectors:usize)->usize {
    (survey_detectors/2).min(2)
}

/// Protective value for an actually owned infiltratable asset; no guess
/// about an enemy's chosen target or presence is needed.
pub fn infiltration_value(critical:bool,spyable:bool)->Option<u8>{
    spyable.then_some(if critical{3}else{1})
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn detector_quota_keeps_survey_capacity_and_caps_guard_stock(){
        assert_eq!(detector_quota(0),0);
        assert_eq!(detector_quota(1),0);
        assert_eq!(detector_quota(2),1);
        assert_eq!(detector_quota(3),1);
        assert_eq!(detector_quota(10),2);
        assert_eq!(infiltration_value(true,false),None);
        assert!(infiltration_value(true,true)>infiltration_value(false,true));
    }

    #[test]fn quiet_watch_spreads_before_reinforcing_and_avoids_crowds(){
        let a=WatchCandidate{asset:1,cell:(10,10),value:3,distance:6,assigned:1};
        let b=WatchCandidate{asset:2,cell:(20,20),value:2,distance:9,assigned:0};
        assert!(watch_rank(b,&[]).unwrap()<watch_rank(a,&[]).unwrap());
        assert!(watch_rank(a,&[(12,12)]).is_none());
        assert!(watch_rank(WatchCandidate{assigned:2,..a},&[]).is_none());
        assert!(watch_rank(WatchCandidate{distance:25,..b},&[]).is_none());
    }
    #[test]fn risk_increases_near_critical_actual_asset(){
        assert!(capture_risk(1,19,true).is_none());
        assert!(capture_risk(1,3,true).unwrap().urgency>capture_risk(2,9,false).unwrap().urgency);
    }
    #[test]fn scarce_responder_covers_second_intruder(){
        let rows=[Response{actor:1,target:10,urgency:4,distance:1},
            Response{actor:1,target:11,urgency:4,distance:3},
            Response{actor:2,target:10,urgency:4,distance:2}];
        let out=distribute(&rows,&[],&[],24);
        assert_eq!(out.get(&1),Some(&11));assert_eq!(out.get(&2),Some(&10));
    }
    #[test]fn active_fire_distinct_from_planned_busy(){
        let rows=[Response{actor:2,target:10,urgency:5,distance:4},
            Response{actor:3,target:10,urgency:5,distance:5}];
        assert!(distribute(&rows,&[(1,10)],&[],24).is_empty());
        assert_eq!(distribute(&rows,&[],&[1],24).len(),1);
    }
    #[test]fn urgent_asset_outweighs_noncritical_contact(){
        let rows=[Response{actor:1,target:10,urgency:0,distance:1},
            Response{actor:1,target:11,urgency:5,distance:8}];
        assert_eq!(distribute(&rows,&[],&[],24).get(&1),Some(&11));
    }
}
