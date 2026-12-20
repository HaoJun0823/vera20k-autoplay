//! AP062 immutable map-layout topology. Labels are opaque and local to one
//! movement row, never interchangeable between land, water or other rows.
//! The host freezes them once from authored geography. Not current vision,
//! current occupancy, a path, an ETA, or permission to issue native orders.
use std::collections::{BTreeMap,BTreeSet};
pub type Cell=(u16,u16);
pub type Mobility=u8;
pub type Region=u32;
const MAX_CELLS:usize=1_048_576;
const MAX_ROWS:usize=16;

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Plane{width:u16,height:u16,labels:Box<[Region]>}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Access{Connected,Separated,Unknown,NoEntry}
impl Plane{
    pub fn new(width:u16,height:u16,labels:Vec<Region>)->Option<Self>{
        let n=usize::from(width).checked_mul(usize::from(height))?;
        (n>0&&n<=MAX_CELLS&&labels.len()==n).then(||Self{width,height,labels:labels.into_boxed_slice()})
    }
    /// None means outside the supplied plane, zero means a known blocked cell.
    pub fn label(&self,cell:Cell)->Option<Region>{
        (cell.0<self.width&&cell.1<self.height).then(||self.labels[usize::from(cell.1)*usize::from(self.width)+usize::from(cell.0)])
    }
    pub fn region(&self,cell:Cell)->Option<Region>{self.label(cell).filter(|&r|r!=0)}
    pub fn access(&self,starts:&[Cell],posts:&[Cell])->Access{
        let mut uncertain=starts.is_empty()||posts.is_empty();
        let mut origins=BTreeSet::new();let mut goals=BTreeSet::new();
        for &at in starts{match self.region(at){Some(r)=>{origins.insert(r);},None=>uncertain=true}}
        for &at in posts{match self.label(at){Some(0)=>{},Some(r)=>{goals.insert(r);},None=>uncertain=true}}
        if origins.iter().any(|r|goals.contains(r)){return Access::Connected;}
        // Missing/blocked origins are not proof of isolated geography. A
        // mobile unit can be standing on a cell opened after map load.
        if uncertain||origins.is_empty(){Access::Unknown}
        else if goals.is_empty(){Access::NoEntry}else{Access::Separated}
    }
    pub fn region_count(&self)->usize{self.labels.iter().copied().filter(|&r|r!=0).collect::<BTreeSet<_>>().len()}
}
#[derive(Debug,Clone,Default)]
pub struct Map{rows:BTreeMap<Mobility,Plane>}
impl Map{
    pub fn insert(&mut self,row:Mobility,plane:Plane)->bool{
        if self.rows.len()>=MAX_ROWS&&!self.rows.contains_key(&row){return false;}
        self.rows.insert(row,plane);true
    }
    pub fn row(&self,row:Mobility)->Option<&Plane>{self.rows.get(&row)}
    pub fn access(&self,row:Mobility,starts:&[Cell],posts:&[Cell])->Access{
        self.row(row).map_or(Access::Unknown,|p|p.access(starts,posts))
    }
    pub fn rows(&self)->usize{self.rows.len()}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RegionalMethod{Direct,AmphibiousCandidate,AirCandidate,Unknown,NoEntry}
/// Ground origins and ground posts must be genuine witnessed/authored
/// potential endpoints. An amphibious row is alternate CONNECTIVITY only,
/// not a proof of carrier availability, shoreline, cargo, or a safe voyage.
pub fn method(ground:Access,alternate:Access)->RegionalMethod{
    match ground{
        Access::Connected=>RegionalMethod::Direct,
        Access::Separated if alternate==Access::Connected=>RegionalMethod::AmphibiousCandidate,
        Access::Separated if alternate==Access::Separated||alternate==Access::NoEntry=>RegionalMethod::AirCandidate,
        Access::NoEntry=>RegionalMethod::NoEntry,
        _=>RegionalMethod::Unknown,
    }
}
/// Authored launch-marker comparison. No claim about occupied enemy slots.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct LaunchRoute{pub marker:Cell,pub access:Access,pub distance:u32}
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct OpeningShape{pub direct:u32,pub separated:u32,pub unknown:u32,pub nearest_direct:Option<u32>}
impl OpeningShape{
    pub fn crossing_for_all_known(self)->bool{self.separated>0&&self.direct==0&&self.unknown==0}
}
pub fn opening_shape(routes:&[LaunchRoute])->OpeningShape{
    let mut report=OpeningShape::default();
    for row in routes{
        match row.access{
            Access::Connected=>{report.direct+=1;report.nearest_direct=Some(report.nearest_direct.map_or(row.distance,|d|d.min(row.distance)));},
            Access::Separated=>report.separated+=1,
            _=>report.unknown+=1,
        }
    }
    report
}
/// Select a bounded observation point within a conservative Manhattan sight
/// radius. Only endpoints approved by the caller are ranked; the method
/// never reaches or assigns the actor. Stable tie-break for deterministic AI.
pub fn observation_post(from:Cell,target:Cell,sight:u16,mut admissible:impl FnMut(Cell)->bool)->Option<Cell>{
    if sight<2{return None;}
    let radius=i32::from(sight.saturating_sub(1).min(12));
    let mut candidates=Vec::new();
    for dx in -radius..=radius{
        for dy in -radius..=radius{
            let d=dx.abs()+dy.abs();
            if d==0||d>radius{continue;}
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(target.0)+dx),u16::try_from(i32::from(target.1)+dy))else{continue;};
            let at=(x,y);
            if at!=from{
                let travel=u32::from(from.0.abs_diff(x))+u32::from(from.1.abs_diff(y));
                candidates.push((travel,d,at));
            }
        }
    }
    candidates.sort_unstable();
    candidates.into_iter().take(312).map(|(_,_,at)|at).find(|&at|admissible(at))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn components_are_row_local_and_missing_is_not_separated(){
        let ground=Plane::new(5,1,vec![1,1,0,2,2]).unwrap();
        let amphibious=Plane::new(5,1,vec![7,7,7,7,7]).unwrap();
        let mut map=Map::default();map.insert(0,ground);map.insert(1,amphibious);
        assert_eq!(map.access(0,&[(0,0)],&[(4,0)]),Access::Separated);
        assert_eq!(map.access(1,&[(0,0)],&[(4,0)]),Access::Connected);
        assert_eq!(method(map.access(0,&[(0,0)],&[(4,0)]),map.access(1,&[(0,0)],&[(4,0)])),RegionalMethod::AmphibiousCandidate);
        assert_eq!(map.access(0,&[(2,0)],&[(4,0)]),Access::Unknown);
        assert_eq!(map.access(0,&[(0,0)],&[(2,0)]),Access::NoEntry);
        assert_eq!(map.access(0,&[(0,0)],&[(5,0)]),Access::Unknown);
        assert_eq!(map.access(9,&[(0,0)],&[(4,0)]),Access::Unknown);
        assert_eq!(method(Access::Separated,Access::Unknown),RegionalMethod::Unknown);
        assert_eq!(method(Access::Separated,Access::Separated),RegionalMethod::AirCandidate);
    }
    #[test]fn alternative_origin_is_direct_and_invalid_size_is_rejected(){
        let p=Plane::new(5,1,vec![1,1,0,2,2]).unwrap();
        assert_eq!(p.access(&[(0,0),(4,0)],&[(3,0)]),Access::Connected);
        assert!(Plane::new(4,2,vec![1,2]).is_none());
    }
    #[test]fn potential_starts_are_not_enemy_ownership_or_global_negative(){
        let row=|access,distance|LaunchRoute{marker:(0,0),access,distance};
        let r=opening_shape(&[row(Access::Separated,9),row(Access::Unknown,8)]);
        assert!(!r.crossing_for_all_known());
        assert!(opening_shape(&[row(Access::Separated,9)]).crossing_for_all_known());
        let r=opening_shape(&[row(Access::Connected,22),row(Access::Connected,7)]);
        assert_eq!(r.nearest_direct,Some(7));assert!(!r.crossing_for_all_known());
    }
    #[test]fn shore_observer_does_not_need_goal_perimeter(){
        let post=observation_post((0,5),(5,5),4,|(x,_)|x<=2);
        assert_eq!(post,Some((2,5)));
        assert_eq!(observation_post((0,5),(5,5),2,|(x,_)|x<=2),None);
    }
}
