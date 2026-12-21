//! AP086: conditional short local firing-position advice. No native movement,
//! attack readiness, loss receipt or permission to waive a hard hazard.
use crate::combat_value::Fire;
use super::{formation::{Cell,distance},engagement,risk};

/// Current selected weapon geometry in leptons; the result is a hint only.
/// The caller separately checks actual native reach and all route vetoes.
pub fn firing_step(from:Cell,post:Cell,target:Cell,reach:i32,minimum:i32)->bool{
    let travel=distance(from,post);
    if !(1..=4).contains(&travel)||post==target||distance(post,target)>=distance(from,target)
        ||reach<=0{return false;}
    let dx=u128::from(post.0.abs_diff(target.0))*256;
    let dy=u128::from(post.1.abs_diff(target.1))*256;
    let square=dx*dx+dy*dy;
    square<=u128::from(reach as u32).pow(2)
        &&square>=u128::from(minimum.max(0) as u32).pow(2)
}

/// Pessimistic whole-leg exposure plus a short initial firing interval.
/// No friendly potential or promised damage can lower incoming risk.
pub fn entry_loss(health:u64,target_hp:u64,outgoing:Fire,incoming:Fire,
    recovery:Option<u64>,travel:u64)->Option<u64>{
    if health==0||target_hp==0||travel>60||incoming.unknown{return None;}
    let rate=engagement::sustained(outgoing)?.saturating_sub(recovery.unwrap_or(0));
    if rate==0||rate<target_hp.div_ceil(5){return None;}
    let loss=risk::damage(incoming,travel.saturating_add(30))?;
    (loss<=health.saturating_mul(300)/1000).then_some(loss)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn useful_short_post_is_not_native_range_confirmation(){
        assert!(firing_step((5,5),(8,5),(12,5),1024,0));
        assert!(!firing_step((5,5),(10,5),(12,5),1024,0));
        assert!(!firing_step((9,5),(12,5),(12,5),1024,0));
        assert!(!firing_step((5,5),(8,5),(12,5),1024,1280));
    }
    #[test]fn known_small_loss_can_be_quoted_without_future_allies(){
        let out=Fire{volley:10_000,per90:50_000,unknown:false};
        let incoming=Fire{volley:5_000,per90:15_000,unknown:false};
        assert_eq!(entry_loss(100_000,100_000,out,incoming,None,30),Some(15_000));
        assert_eq!(entry_loss(100_000,100_000,out,incoming,Some(32_500),30),None);
        assert_eq!(entry_loss(100_000,100_000,out,incoming,None,61),None);
        assert_eq!(entry_loss(100_000,100_000,out,Fire{unknown:true,..incoming},None,30),None);
        assert_eq!(entry_loss(20_000,100_000,out,incoming,None,30),None);
    }
}
