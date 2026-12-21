//! Host-neutral standoff geometry and execution policy. Range compatibility
//! is not damage output: spawned missiles are never assigned fictitious DPS.
pub type Cell = (u16,u16);

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Annulus { pub inner:i32, pub outer:i32 }
impl Annulus {
    pub fn from_range(minimum:i32,maximum:i32,units_per_cell:i32)->Option<Self>{
        if units_per_cell<=0||maximum<=minimum{return None;}
        let inner=minimum.max(0)/units_per_cell+1;
        let outer=(maximum/units_per_cell-1).clamp(0,32);
        (outer>=inner).then_some(Self{inner,outer})
    }
    pub fn contains(self,at:Cell,target:Cell)->bool{
        let x=i64::from(at.0)-i64::from(target.0);
        let y=i64::from(at.1)-i64::from(target.1);
        let d=x*x+y*y;
        d>=i64::from(self.inner).pow(2)&&d<=i64::from(self.outer).pow(2)
    }
    pub fn posts(self,target:Cell)->impl Iterator<Item=Cell>{
        (self.inner.max(self.outer-3)..=self.outer).rev().flat_map(move |r|
            [(r,0),(-r,0),(0,r),(0,-r),(r*3/4,r/2),(r*3/4,-r/2),
             (-r*3/4,r/2),(-r*3/4,-r/2),(r/2,r*3/4),(-r/2,r*3/4),
             (r/2,-r*3/4),(-r/2,-r*3/4)].into_iter().filter_map(move |(x,y)|{
                let at=(u16::try_from(i32::from(target.0)+x).ok()?,
                    u16::try_from(i32::from(target.1)+y).ok()?);
                self.contains(at,target).then_some(at)
            }))
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Method { Fire, Hold, Stage, Withdraw, Review }
pub fn method(visible:bool,compatible:bool,safe_here:bool,ready:bool,
    reachable_post:bool,no_effect:bool)->Method{
    specialist_method(visible,compatible,safe_here,ready,false,reachable_post,no_effect)
}
/// A known payload cycle may keep the current safe firing post.
pub fn specialist_method(visible:bool,compatible:bool,safe_here:bool,ready:bool,
    waiting_at_post:bool,reachable_post:bool,review:bool)->Method{
    if !safe_here{return Method::Withdraw;}
    if !visible||!compatible||review{return Method::Review;}
    if ready{return Method::Fire;}
    if waiting_at_post{return Method::Hold;}
    if reachable_post{return Method::Stage;}
    Method::Review
}

/// Delayed ground-impact weapons have no reliable mobile hit forecast.
/// This conservative first slice authorizes only real fixed structures.
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum TargetValue { Ordinary, Utility, Economy, Production, KeyDefense, Strategic }
pub fn target_value(fixed:bool,strategic:bool,defense:bool,production:bool,economy:bool,utility:bool)
    ->Option<TargetValue>{
    if !fixed{return None;}
    Some(if strategic{TargetValue::Strategic}else if defense{TargetValue::KeyDefense}
        else if production{TargetValue::Production}else if economy{TargetValue::Economy}
        else if utility{TargetValue::Utility}else{TargetValue::Ordinary})
}

/// Rank an actual feasible objective; do not invent damage or impact odds.
/// Incumbents are retained before comparing fresh candidates, and ready
/// bodies outrank speculative staging among equal value opportunities.
pub fn target_rank(continuing:bool,value:TargetValue,ready:usize,stock:usize,distance:i32,id:u64)
    ->(bool,TargetValue,usize,usize,std::cmp::Reverse<i32>,std::cmp::Reverse<u64>){
    (continuing,value,ready,stock,std::cmp::Reverse(distance),std::cmp::Reverse(id))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn delayed_impact_prefers_fixed_valuable_targets(){
        assert_eq!(target_value(false,true,true,true,true,true),None);
        let plant=target_value(true,false,false,true,false,false).unwrap();
        let misc=target_value(true,false,false,false,false,false).unwrap();
        assert!(target_rank(false,plant,1,1,12,2)>target_rank(false,misc,2,2,1,1));
        assert!(target_rank(true,misc,0,1,8,1)>target_rank(false,plant,2,2,1,2));
        assert!(target_rank(false,plant,1,1,12,2)>target_rank(false,plant,0,1,1,1));
    }

    #[test] fn minimum_and_outer_margin(){
        let a=Annulus::from_range(5*256,18*256,256).unwrap();
        assert!(!a.contains((55,50),(50,50)));
        assert!(a.contains((56,50),(50,50)));
        assert!(!a.contains((68,50),(50,50)));
        assert!(a.posts((2,2)).all(|p|a.contains(p,(2,2))));
        assert!(Annulus::from_range(7*256,7*256,256).is_none());
    }
    #[test] fn reload_hold_never_overrides_safety_or_review(){
        assert_eq!(specialist_method(true,true,true,false,true,true,false),Method::Hold);
        assert_eq!(specialist_method(true,true,false,false,true,true,false),Method::Withdraw);
        assert_eq!(specialist_method(true,true,true,false,true,true,true),Method::Review);
    }
    #[test] fn safety_before_fire_or_stage(){
        assert_eq!(method(true,true,false,true,true,false),Method::Withdraw);
        assert_eq!(method(true,true,true,true,false,false),Method::Fire);
        assert_eq!(method(true,true,true,false,true,false),Method::Stage);
        assert_eq!(method(true,true,true,true,true,true),Method::Review);
        assert_eq!(method(false,true,true,true,true,false),Method::Review);
    }
}
