//! AP042 read-only action comparisons. The adapter supplies current contact,
//! rule and route evidence. Unknown estimates never become native guarantees.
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
    fn field_needs_return_and_accounts_for_richness_and_crowd(){
        let a=MiningField{cell:1,stage:1,outbound:2,returning:Some(12),competitors:3};
        let b=MiningField{cell:2,stage:7,outbound:8,returning:Some(3),competitors:0};
        assert_eq!(choose_mining(&[a,b,MiningField{cell:3,returning:None,..b}]),Some(2));
        assert_eq!(choose_mining(&[MiningField{cell:3,returning:None,..b}]),None);
    }
}
