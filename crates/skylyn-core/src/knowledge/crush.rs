//! Short, bounded collision geometry. Visible observations only; not a path,
//! engine collision guarantee, or authority to order an actor.
use super::belief::{Cell,Sighting};
pub const HORIZON:u64=12;
const MAX_DRIFT:i64=3;
const SCALE:i64=16;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Corridor {pub from:Cell,pub to:Cell}

pub fn project(cell:Cell,now:u64,last:Sighting,previous:Option<Sighting>,speed:u64)->Cell{
    let Some(age)=now.checked_sub(last.tick)else{return cell;};
    if age>15{return cell;}
    let sample=if cell!=last.cell&&age>0{Some(last)}
        else if age<=5{previous}else{None};
    let Some(p)=sample else{return cell;};
    let Some(dt)=now.checked_sub(p.tick).filter(|&dt|dt>0&&dt<=30)else{return cell;};
    let drift=(speed.saturating_mul(HORIZON)/256).min(MAX_DRIFT as u64) as i64;
    let component=|current:u16,old:u16|{
        let d=(i64::from(current)-i64::from(old))*HORIZON as i64/dt as i64;
        (i64::from(current)+d.clamp(-drift,drift)).clamp(0,i64::from(u16::MAX)) as u16
    };
    (component(cell.0,p.cell.0),component(cell.1,p.cell.1))
}
fn square(a:Cell,b:Cell)->i64{
    let x=i64::from(a.0)-i64::from(b.0);
    let y=i64::from(a.1)-i64::from(b.1);
    x*x+y*y
}
impl Corridor{
    /// Squared clearance scaled by 16, truncated conservatively.
    pub fn clearance(self,at:Cell)->i64{
        let x=i64::from(self.to.0)-i64::from(self.from.0);
        let y=i64::from(self.to.1)-i64::from(self.from.1);
        let a=i64::from(at.0)-i64::from(self.from.0);
        let b=i64::from(at.1)-i64::from(self.from.1);
        let len=x*x+y*y;let dot=a*x+b*y;
        if len==0||dot<=0{return square(at,self.from)*SCALE;}
        if dot>=len{return square(at,self.to)*SCALE;}
        let cross=i128::from(a)*i128::from(y)-i128::from(b)*i128::from(x);
        (cross*cross*i128::from(SCALE)/i128::from(len)) as i64
    }
    pub fn imminent(self,at:Cell)->bool{
        square(at,self.from)<=4||self.clearance(at)<=SCALE
    }
}
pub fn rank(at:Cell,hazards:&[Corridor])->(i64,i64){
    (hazards.iter().map(|h|h.clearance(at)).min().unwrap_or(i64::MAX),
     hazards.iter().map(|h|square(at,h.from)).min().unwrap_or(i64::MAX))
}
/// Each sampled step must avoid entering another crusher's danger and may
/// not close on any immediate or projected collision. At least one strict
/// improvement in worst clearance is required at the endpoint.
pub fn improves(from:Cell,via:Cell,to:Cell,hazards:&[Corridor])->bool{
    if from==to||rank(to,hazards)<=rank(from,hazards){return false;}
    hazards.iter().all(|h|{
        let before=h.clearance(from);
        let safe=|at|if h.imminent(from){
            h.clearance(at)>=before&&square(at,h.from)>=square(from,h.from)
        }else{!h.imminent(at)};
        safe(via)&&safe(to)&&(before>SCALE||h.clearance(to)>before)
    })
}
/// Geometric band for the already selected direct weapon.
pub fn firing_band(post:Cell,target:Cell,outer:i32,inner:i32)->bool{
    if outer<=0||post==target{return false;}
    let d=square(post,target)*256*256;
    d<=i64::from(outer).pow(2)&&d>=i64::from(inner.max(0)).pow(2)
}
/// Optional movement must fit the remaining observed native reload.
/// Immediate collision avoidance ignores this timing constraint.
pub fn reload_window(remaining:i32,speed:u64,diagonal:bool)->bool{
    if remaining<=0||speed==0{return false;}
    let length=if diagonal{362u64}else{256u64};
    let travel=length.saturating_add(speed-1)/speed;
    (remaining as u64)>=travel.saturating_add(2)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn s(cell:Cell,tick:u64)->Sighting{Sighting{cell,tick,speed_leptons:64,reach_cells:2}}
    #[test]fn approaching_and_stale(){
        assert_eq!(project((10,10),30,s((10,10),30),Some(s((7,10),15)),64),(12,10));
        assert_eq!(project((10,10),50,s((10,10),30),None,64),(10,10));
        assert_eq!(project((10,10),30,s((10,10),30),Some(s((13,10),15)),64),(8,10));
    }
    #[test]fn unarmed_collision_and_lateral_escape(){
        let h=Corridor{from:(10,10),to:(13,10)};
        assert!(h.imminent((13,10)));
        assert!(improves((13,10),(13,11),(13,12),&[h]));
        assert!(!improves((13,10),(12,10),(11,10),&[h]));
        assert!(!h.imminent((13,13)));
        assert!(!improves((11,10),(12,10),(13,10),&[h]));
    }
    #[test]fn other_crusher_blocks_escape(){
        let a=Corridor{from:(10,10),to:(13,10)};
        let b=Corridor{from:(13,14),to:(13,14)};
        assert!(!improves((13,10),(13,11),(13,12),&[a,b]));
    }
    #[test]fn reload_timing(){
        assert!(!reload_window(0,64,false));
        assert!(!reload_window(5,64,false));
        assert!(reload_window(6,64,false));
        assert!(!reload_window(6,64,true));
        assert!(!reload_window(30,0,false));
        assert!(firing_band((13,10),(10,10),1024,0));
        assert!(!firing_band((15,10),(10,10),1024,0));
    }
}
