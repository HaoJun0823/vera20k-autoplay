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
pub enum Method { Fire, Stage, Withdraw, Review }
pub fn method(visible:bool,compatible:bool,safe_here:bool,ready:bool,
    reachable_post:bool,no_effect:bool)->Method{
    if !safe_here{return Method::Withdraw;}
    if !visible||!compatible||no_effect{return Method::Review;}
    if ready{return Method::Fire;}
    if reachable_post{return Method::Stage;}
    Method::Review
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn minimum_and_outer_margin(){
        let a=Annulus::from_range(5*256,18*256,256).unwrap();
        assert!(!a.contains((55,50),(50,50)));
        assert!(a.contains((56,50),(50,50)));
        assert!(!a.contains((68,50),(50,50)));
        assert!(a.posts((2,2)).all(|p|a.contains(p,(2,2))));
        assert!(Annulus::from_range(7*256,7*256,256).is_none());
    }
    #[test] fn safety_before_fire_or_stage(){
        assert_eq!(method(true,true,false,true,true,false),Method::Withdraw);
        assert_eq!(method(true,true,true,true,false,false),Method::Fire);
        assert_eq!(method(true,true,true,false,true,false),Method::Stage);
        assert_eq!(method(true,true,true,true,true,true),Method::Review);
        assert_eq!(method(false,true,true,true,true,false),Method::Review);
    }
}

/// Continuous witnessed firing opportunity with no meaningful HP decline.
/// This is a timeout of opportunity, not a fabricated count of shots.
#[derive(Debug,Clone,Copy)]
pub struct EffectWatch { start:u64, hp:i32 }
impl EffectWatch {
    pub fn new(now:u64,hp:i32)->Self{Self{start:now,hp}}
    pub fn observe(&mut self,now:u64,hp:i32)->bool{
        if hp<=0||now<self.start{return false;}
        if self.hp.saturating_sub(hp)>1.max(self.hp/50){
            *self=Self::new(now,hp);return false;
        }
        now.saturating_sub(self.start)>=900
    }
}
#[cfg(test)]
mod effect_tests{
    use super::*;
    #[test] fn repaired_target_is_not_infinite_work(){
        let mut w=EffectWatch::new(0,1000);
        assert!(!w.observe(899,1000));
        assert!(w.observe(900,1000));
        let mut w=EffectWatch::new(0,1000);
        assert!(!w.observe(900,970));
        assert!(!w.observe(1799,970));
        assert!(w.observe(1800,970));
    }
}
