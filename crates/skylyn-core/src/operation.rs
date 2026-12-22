//! AP117: marginal organizational work, not the native cash wallet, not
//! simulation ticks or an admission budget. No clocks/cooldowns or commands.
use crate::{Tick,contracts::{DemandRef,PurchaseId},decision::{Goal,Need,NeedKey}};

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct QuotaWork {
    pub previous:u32,pub next:u32,
    /// Upper bound on members whose objective could be kept, not observed stock.
    pub common:u32,pub delta:u32,
}
impl QuotaWork {
    pub fn quote(old:Need,next:Need)->Option<Self>{
        // A change of priority, strategy, capability, window or scope is
        // not merely resizing a roster. Production allowance remains exact.
        if old.threshold==0||next.threshold==0||old.threshold==next.threshold
            ||(Need{threshold:next.threshold,max_new:next.max_new,..old})!=next
            ||!crate::assignment::stock_mission_continues(next.goal)||next.window.is_some(){
            return None;
        }
        Some(Self{previous:old.threshold,next:next.threshold,
            common:old.threshold.min(next.threshold),delta:old.threshold.abs_diff(next.threshold)})
    }
    pub fn prefers_delta(self)->bool{self.common>0}
}

/// The reason for committing a purchase, frozen at proposal and attached to
/// an actor only by the exact native delivery receipt. Not a current lease.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct ProductionPurpose {
    pub purchase:PurchaseId,pub demand:DemandRef,pub goal:Goal,pub key:NeedKey,
    pub priority:u16,pub quoted_cost:i32,pub proposed_at:Tick,
}
impl ProductionPurpose {
    /// Only compare already usable and authorized stock. Exact goal first,
    /// same capability/area second, same capability third; unrelated purposes confer no bonus.
    pub fn affinity(self,goal:Goal,key:NeedKey)->(u8,u16){
        if self.key.capability!=key.capability{return (0,0);}
        (if self.goal==goal&&self.key==key{3}else if self.key==key{2}else{1},self.priority)
    }
}

pub type Cell=(u16,u16);
fn dist(a:Cell,b:Cell)->u64{u64::from(a.0.abs_diff(b.0).max(a.1.abs_diff(b.1)))}
/// Relative travel work, in fixed-point cell/speed units. Include the
/// opportunity cost of detouring from the current native destination,
/// not sunk distance already traveled. Never used to veto emergency work.
pub fn optional_trip(from:Cell,to:Cell,speed:i32,native:Option<Cell>)->(u64,u64){
    let speed=u64::try_from(speed.max(1)).unwrap_or(1);
    let travel=dist(from,to)*1024/speed;
    let detour=native.filter(|&p|p!=from&&p!=to).map_or(0,|p|{
        // one relative cell of restart work plus extra route length
        (dist(from,to).saturating_add(dist(to,p)).saturating_sub(dist(from,p))+1)*1024/speed
    });
    (travel.saturating_add(detour),travel)
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{decision::{Area,Capability},demand::Purpose,contracts::DecisionRef};
    fn need(n:u32)->Need{Need{goal:Goal::Muster,key:NeedKey{capability:Capability::LineCombat,area:Area::Field},
        purpose:Purpose::ImmediateTask,threshold:n,max_new:0,priority:87,window:None,requires_forces:true}}
    #[test]fn quota_delta_does_not_relax_semantic_change(){
        let q=QuotaWork::quote(need(37),need(35)).unwrap();
        assert_eq!((q.common,q.delta),(35,2));assert!(q.prefers_delta());
        assert!(QuotaWork::quote(need(37),Need{priority:90,..need(35)}).is_none());
        assert!(QuotaWork::quote(need(37),Need{goal:Goal::Defense,..need(35)}).is_none());
        assert!(QuotaWork::quote(need(37),need(37)).is_none());
    }
    #[test]fn origin_weight_is_relative_to_the_current_legal_goal(){
        let p=ProductionPurpose{purchase:PurchaseId(1),demand:DemandRef{decision:DecisionRef{
            id:crate::contracts::DecisionId(1),revision:1},slot:0},goal:Goal::Muster,key:need(1).key,
            priority:87,quoted_cost:700,proposed_at:5};
        assert_eq!(p.affinity(Goal::Muster,p.key),(3,87));
        assert_eq!(p.affinity(Goal::Rebuild,p.key),(2,87));
        assert_eq!(p.affinity(Goal::Defense,NeedKey{area:Area::Home,..p.key}),(1,87));
    }
    #[test]fn an_optional_detour_costs_more_than_the_same_idle_trip(){
        assert!(optional_trip((0,0),(2,0),5,None)<optional_trip((0,0),(2,0),5,Some((0,8))));
        assert_eq!(optional_trip((0,0),(2,0),5,None),optional_trip((0,0),(2,0),5,Some((2,0))));
        assert!(optional_trip((1,0),(0,0),4,None)<optional_trip((20,0),(0,0),10,None));
    }
}
