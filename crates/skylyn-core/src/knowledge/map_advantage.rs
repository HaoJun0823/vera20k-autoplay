//! AP070 static map opportunity tools. Authored terrain is NOT live vision,
//! enemy ownership, available cash, safe movement or permission to act.
//! Deterministic, bounded search; the host supplies only authorized facts.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet,BinaryHeap}};
use super::topology::{Cell,Plane};

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct MineralCover {
    pub cells:usize,
    /// Density proxy from the overlay's authored/last-seen stage.
    pub density:u64,
    /// Value-weighted density, not an actual sale or income forecast.
    pub known_weight:u64,
    pub unpriced_cells:usize,
}
pub fn mineral_cover(stages:&BTreeMap<Cell,u8>,at:Cell,reach:u16,
    mut unit_value:impl FnMut(Cell)->Option<u64>)->MineralCover {
    let mut q=MineralCover::default();
    let r=reach.min(24);
    if r==0{return q;}
    for (&p,&stage) in stages.range((at.0.saturating_sub(r),0)..=(at.0.saturating_add(r),u16::MAX)){
        let dx=u64::from(at.0.abs_diff(p.0));let dy=u64::from(at.1.abs_diff(p.1));
        if dx*dx+dy*dy>u64::from(r)*u64::from(r){continue;}
        let density=u64::from(stage)+1;
        q.cells+=1;q.density=q.density.saturating_add(density);
        match unit_value(p){
            Some(v)=>q.known_weight=q.known_weight.saturating_add(density.saturating_mul(v)),
            None=>q.unpriced_cells+=1,
        }
    }
    q
}
impl MineralCover{
    /// Candidate evidence: a meaningful field even before the enemy arrives.
    /// Not a promise of future enemies or proof an isolated billet is safe.
    pub fn meaningful(self)->bool{self.cells>=4}
    /// Comparative utility points (not currency). Preserve an explicit
    /// unpriced component so an unknown mineral class is not valued at zero.
    pub fn control_value(self,potential_corridors:usize)->u64{
        self.density.saturating_mul(4).saturating_add(self.known_weight/10)
            .saturating_add((potential_corridors.min(8) as u64).saturating_mul(80))
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum GroundRoute{Direct,WallClearCandidate,NoGroundCandidate,Unknown}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct RouteQuote{pub method:GroundRoute,pub steps:Option<u32>,pub walls:Option<u32>,pub post:Option<Cell>}

#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
struct Cost{walls:u32,steps:u32}
/// A four-neighbor conservative route model over the immutable labels.
/// Direct routes take precedence over speculative wall clearing. A blocked
/// NON-wall cell cannot be traversed. The wall set denotes authored obstacles
/// only; destroyability, weapon, access, cost and current existence are not
/// established. The route is never handed to the native command queue.
pub struct RouteField{
    best:BTreeMap<Cell,Cost>,
    parent:BTreeMap<Cell,Cell>,
    complete:bool,
}
impl RouteField{
    pub fn read(plane:&Plane,origins:&[Cell],walls:&BTreeSet<Cell>,budget:usize)->Self{
        let mut best=BTreeMap::new();let mut parent=BTreeMap::new();
        let mut heap=BinaryHeap::new();
        for &at in origins{
            if plane.region(at).is_some()&&!walls.contains(&at){
                let c=Cost{walls:0,steps:0};
                best.insert(at,c);heap.push(Reverse((c,at)));
            }
        }
        let mut complete=!heap.is_empty();let mut visited=0usize;
        while let Some(Reverse((cost,at)))=heap.pop(){
            if best.get(&at)!=Some(&cost){continue;}
            if visited>=budget.min(131_072){complete=false;break;}
            visited+=1;
            let Some(label)=plane.label(at)else{continue;};
            let wall_here=walls.contains(&at);
            for (dx,dy) in [(0i32,-1i32),(-1,0),(1,0),(0,1)]{
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),u16::try_from(i32::from(at.1)+dy))else{continue;};
                let to=(x,y);
                let Some(next)=plane.label(to)else{continue;};
                let wall=walls.contains(&to);
                if next==0&&!wall{continue;}
                if !wall&&!wall_here&&(label==0||label!=next){continue;}
                let c=Cost{walls:cost.walls+u32::from(wall),steps:cost.steps+1};
                // Keep search bounded even on a MOD with an entire wall maze.
                if c.walls>8{complete=false;continue;}
                if best.get(&to).is_none_or(|&old|c<old){
                    best.insert(to,c);parent.insert(to,at);heap.push(Reverse((c,to)));
                }
            }
        }
        Self{best,parent,complete}
    }
    pub fn quote(&self,posts:&[Cell])->RouteQuote{
        if let Some((cost,post))=posts.iter().filter_map(|&at|self.best.get(&at).map(|&c|(c,at))).min(){
            return RouteQuote{method:if cost.walls==0{GroundRoute::Direct}else{GroundRoute::WallClearCandidate},
                steps:Some(cost.steps),walls:Some(cost.walls),post:Some(post)};
        }
        RouteQuote{method:if self.complete&&!posts.is_empty(){GroundRoute::NoGroundCandidate}else{GroundRoute::Unknown},
            steps:None,walls:None,post:None}
    }
    /// A modeled candidate corridor, not a native path or safe-order grant.
    pub fn path(&self,post:Cell)->Option<Vec<Cell>>{
        let steps=self.best.get(&post)?.steps as usize;
        let mut path=vec![post];
        while path.len()<=steps{
            path.push(*self.parent.get(path.last()?)?);
        }
        path.reverse();Some(path)
    }
}

/// All perimeter cells, including walls. No synthetic jump across an
/// inaccessible foundation. The host still checks native entry geometry.
pub fn perimeter(anchor:Cell,width:u16,height:u16)->Vec<Cell>{
    let (w,h)=(i32::from(width.clamp(1,64)),i32::from(height.clamp(1,64)));
    let mut out=BTreeSet::new();
    for x in -1..=w{for y in -1..=h{
        if x!=-1&&x!=w&&y!=-1&&y!=h{continue;}
        let (Ok(rx),Ok(ry))=(u16::try_from(i32::from(anchor.0)+x),u16::try_from(i32::from(anchor.1)+y))else{continue;};
        out.insert((rx,ry));
    }}
    out.into_iter().collect()
}

/// Pure L1 advisory: protect explicit recovery/commitment reserve first.
/// Excess funds are an opportunity budget only, never a purchase mandate.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Capital{pub free:u64,pub protected:u64,pub deployable:u64}
pub fn capital(free:u64,protected:u64,working_income:bool)->Capital{
    let protected=if working_income{protected.min(free)}else{free};
    Capital{free,protected,deployable:free.saturating_sub(protected)}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn gems_and_density_are_not_just_tile_count(){
        let a=BTreeMap::from([((1,1),2),((1,2),2),((2,1),2),((2,2),2)]);
        let ordinary=mineral_cover(&a,(1,1),3,|_|Some(25));
        let rich=mineral_cover(&a,(1,1),3,|_|Some(50));
        assert_eq!(ordinary.cells,4);assert_eq!(rich.known_weight,ordinary.known_weight*2);
        assert!(rich.meaningful());assert!(rich.control_value(0)>ordinary.control_value(0));
        let unknown=mineral_cover(&a,(1,1),3,|_|None);
        assert_eq!(unknown.unpriced_cells,4);assert_eq!(unknown.known_weight,0);
    }
    #[test]fn wall_is_conditional_and_ordinary_blocked_cell_is_not_a_route(){
        let p=Plane::new(5,1,vec![1,1,0,2,2]).unwrap();
        let q=RouteField::read(&p,&[(0,0)],&BTreeSet::new(),32);
        assert_eq!(q.quote(&[(4,0)]).method,GroundRoute::NoGroundCandidate);
        let walls=BTreeSet::from([(2,0)]);
        let q=RouteField::read(&p,&[(0,0)],&walls,32);
        assert_eq!(q.quote(&[(4,0)]),RouteQuote{method:GroundRoute::WallClearCandidate,steps:Some(4),walls:Some(1),post:Some((4,0))});
        assert_eq!(q.path((4,0)).unwrap().len(),5);
    }
    #[test]fn direct_detour_preferred_over_clear_and_budget_is_unknown(){
        let p=Plane::new(3,2,vec![1,0,1,1,1,1]).unwrap();
        let w=BTreeSet::from([(1,0)]);
        let q=RouteField::read(&p,&[(0,0)],&w,20);
        assert_eq!(q.quote(&[(2,0)]).method,GroundRoute::Direct);
        assert_eq!(q.quote(&[(2,0)]).steps,Some(4));
        let q=RouteField::read(&p,&[(0,0)],&w,0);
        assert_eq!(q.quote(&[(2,0)]).method,GroundRoute::Unknown);
    }
    #[test]fn no_income_preserves_current_capital_and_reserve_is_not_double_spent(){
        assert_eq!(capital(14_000,3_000,true).deployable,11_000);
        assert_eq!(capital(2_000,3_000,true).deployable,0);
        assert_eq!(capital(2_000,500,false).deployable,0);
    }
}
