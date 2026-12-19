//! AP039: bounded known-world route search. The caller supplies terrain,
//! compatible risk and the operation budget. An absent route is not proof
//! of global unreachability. No native path, actor, world or fog access.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet,BinaryHeap}};
use super::QueryBudget;
pub type Cell=(u16,u16);
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Status{Reached,Partial,BudgetExhausted,NoKnownRoute}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Route{pub status:Status,pub cells:Vec<Cell>,pub cost:u64,pub expanded:usize}
fn dist(a:Cell,b:Cell)->u64{u64::from(a.0.abs_diff(b.0))+u64::from(a.1.abs_diff(b.1))}
pub fn search(start:Cell,goals:&[Cell],budget:&mut QueryBudget,
    mut edge:impl FnMut(Cell,Cell)->Option<u16>)->Route{
    let goals:BTreeSet<_>=goals.iter().copied().take(64).collect();
    if goals.is_empty(){return Route{status:Status::NoKnownRoute,cells:vec![],cost:0,expanded:0};}
    let estimate=|c|goals.iter().map(|&g|dist(c,g)).min().unwrap_or(0);
    let mut open=BinaryHeap::new();let mut prev=BTreeMap::new();let mut costs=BTreeMap::new();
    open.push(Reverse((estimate(start),0u64,start)));costs.insert(start,0);
    let mut best=start;let mut expanded=0;let mut status=Status::NoKnownRoute;
    while let Some(Reverse((_,cost,at)))=open.pop(){
        if costs.get(&at)!=Some(&cost){continue;}
        if !budget.take(1){status=Status::BudgetExhausted;break;}
        expanded+=1;
        if (estimate(at),cost,at)<(estimate(best),costs[&best],best){best=at;}
        if goals.contains(&at){best=at;status=Status::Reached;break;}
        for (x,y) in [(0i32,1i32),(1,0),(0,-1),(-1,0)]{
            let (Ok(nx),Ok(ny))=(u16::try_from(i32::from(at.0)+x),u16::try_from(i32::from(at.1)+y))else{continue;};
            if !budget.take(1){status=Status::BudgetExhausted;break;}
            let next=(nx,ny);let Some(step)=edge(at,next).filter(|&n|n>0)else{continue;};
            let next_cost=cost.saturating_add(u64::from(step));
            if costs.get(&next).is_some_and(|&old|old<=next_cost){continue;}
            costs.insert(next,next_cost);prev.insert(next,at);
            open.push(Reverse((next_cost.saturating_add(estimate(next)),next_cost,next)));
        }
        if status==Status::BudgetExhausted{break;}
    }
    if status==Status::NoKnownRoute&&best!=start{status=Status::Partial;}
    let mut cells=vec![best];let mut at=best;
    while at!=start{let Some(&before)=prev.get(&at)else{break;};cells.push(before);at=before;}
    cells.reverse();
    Route{status,cells,cost:costs.get(&best).copied().unwrap_or(0),expanded}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn route_around_blocked_middle(){
        let r=search((0,0),&[(4,0)],&mut QueryBudget::new(400),|_,(x,y)|
            (x<=4&&y<=2&&!(x==2&&y==0)).then_some(1));
        assert_eq!(r.status,Status::Reached);assert_eq!(r.cost,6);assert!(!r.cells.contains(&(2,0)));
    }
    #[test]fn unknown_is_not_a_traversable_cell_or_global_negative(){
        let r=search((0,0),&[(4,0)],&mut QueryBudget::new(200),|_,(x,y)|(x<=1&&y==0).then_some(1));
        assert_eq!(r.status,Status::Partial);assert_eq!(r.cells.last(),Some(&(1,0)));
        let r=search((0,0),&[(9,9)],&mut QueryBudget::new(1),|_,_|Some(1));
        assert_eq!(r.status,Status::BudgetExhausted);
    }
}
