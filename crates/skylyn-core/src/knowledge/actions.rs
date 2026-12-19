//! AP042 read-only action comparisons. The adapter supplies current contact,
//! rule and route evidence. Unknown estimates never become native guarantees.
use crate::Tick;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct LocalFire<K>{
    pub target:K,
    pub value:u64,
    pub finish:Option<Tick>,
    pub incoming90_milli:Option<u64>,
    pub own_health:u64,
    pub retaliates:bool,
    pub defended_threat:bool,
    pub assigned:bool,
    pub current:bool,
    pub distance:u32,
}
/// Relative utility of *already legal* local fire. Include time to effect,
/// damage exposure, protection of an assigned area, and switching friction.
/// Unknown special weapons remain eligible but do not acquire an invented
/// damage or finish estimate. Score is not permission to approach.
pub fn fire_score<K>(c:&LocalFire<K>)->u64{
    let time=c.finish.unwrap_or(360).clamp(15,1800);
    let benefit=c.value.clamp(1,20_000)
        .saturating_add(if c.defended_threat{600}else{0})
        .saturating_add(if c.assigned{250}else{0});
    let exposure=if !c.retaliates{0}else{
        c.incoming90_milli.map_or(500,|rate|{
            rate.saturating_mul(time)/90/c.own_health.max(1)
        }).min(3000)
    };
    let speed=benefit.saturating_mul(1024)/time;
    let score=speed.saturating_mul(1000)/1000u64.saturating_add(exposure);
    // Mild persistence avoids repeatedly resetting the native firing cycle.
    if c.current{score.saturating_add(score/8)}else{score}
}
pub fn choose_fire<K:Copy+Ord>(candidates:&[LocalFire<K>])->Option<K>{
    candidates.iter().max_by_key(|c|(fire_score(c),std::cmp::Reverse(c.distance),
        std::cmp::Reverse(c.target))).map(|c|c.target)
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct MiningField<K>{
    pub cell:K,
    /// Observed ore stage, an ordinal richness proxy, not cargo or cash.
    pub stage:u8,
    pub outbound:u32,
    /// None denotes lack of a verified return; never assume it is free.
    pub returning:Option<u32>,
    pub competitors:u32,
}
/// Trade richness against round trip and local crowding. Distances are
/// adapter-supplied lower-bound proxies, not actual path length or ETA.
pub fn mining_score<K>(c:&MiningField<K>)->Option<u64>{
    let route=u64::from(c.outbound).saturating_add(u64::from(c.returning?));
    let richness=2+u64::from(c.stage.min(15));
    let elapsed=12u64.saturating_add(route).saturating_add(u64::from(c.competitors.min(8))*8);
    Some(richness.saturating_mul(4096)/elapsed)
}
pub fn choose_mining<K:Copy+Ord>(fields:&[MiningField<K>])->Option<K>{
    fields.iter().filter_map(|c|Some((mining_score(c)?,std::cmp::Reverse(c.outbound),
        std::cmp::Reverse(c.cell)))).max().map(|(_,_,cell)|cell.0)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn prefer_effect_to_close_but_expensive_trade(){
        let near=LocalFire{target:1,value:900,finish:Some(600),incoming90_milli:Some(150_000),
            own_health:100,retaliates:true,defended_threat:false,assigned:false,current:true,distance:2};
        let far=LocalFire{target:2,value:500,finish:Some(60),incoming90_milli:None,
            retaliates:false,distance:5,..near};
        assert_eq!(choose_fire(&[near,far]),Some(2));
        assert!(fire_score(&LocalFire{finish:None,..far})>0);
    }
    #[test]
    fn same_value_current_fire_does_not_reset(){
        let a=LocalFire{target:2,value:500,finish:Some(90),incoming90_milli:None,own_health:100,
            retaliates:false,defended_threat:false,assigned:false,current:true,distance:3};
        assert_eq!(choose_fire(&[a,LocalFire{target:1,current:false,..a}]),Some(2));
    }
    #[test]
    fn field_needs_return_and_accounts_for_richness_and_crowd(){
        let a=MiningField{cell:1,stage:1,outbound:2,returning:Some(12),competitors:3};
        let b=MiningField{cell:2,stage:7,outbound:8,returning:Some(3),competitors:0};
        assert_eq!(choose_mining(&[a,b,MiningField{cell:3,returning:None,..b}]),Some(2));
        assert_eq!(choose_mining(&[MiningField{cell:3,returning:None,..b}]),None);
    }
}
