//! AP084: bounded local pressure recommendations. No native fire, lease or
//! prediction of hidden enemy positions is created by these helpers.
use super::formation::{Cell,distance};

#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Contact { Protect, Assist, Economy, Field }

/// Priorities are an L0 recommendation; the caller must qualify the
/// actual actor, weapon, observed contact and candidate route separately.
pub fn contact(protect:bool,assist:bool,economy:bool,ordinary:bool)->Option<Contact>{
    if protect{Some(Contact::Protect)}else if assist{Some(Contact::Assist)}
    else if economy{Some(Contact::Economy)}else if ordinary{Some(Contact::Field)}else{None}
}
pub fn contact_radius(kind:Contact)->u16{
    match kind{Contact::Protect=>16,Contact::Assist=>14,Contact::Economy=>16,Contact::Field=>12}
}
/// A coordinate waypoint should meaningfully close on a witnessed target.
/// Predicted range is only a ranking hint, not a native Ready verdict.
pub fn step_rank(from:Cell,post:Cell,target:Cell,reach:u16,minimum:u16)->Option<(bool,u16,u16,Cell)>{
    let travel=distance(from,post);
    let before=distance(from,target);let after=distance(post,target);
    if !(1..=10).contains(&travel)||after==0||after>12
        ||after<minimum||before.saturating_sub(after)<2{return None;}
    let dx=u64::from(post.0.abs_diff(target.0));let dy=u64::from(post.1.abs_diff(target.1));
    let range=u64::from(reach);
    let hinted=reach>0&&dx*dx+dy*dy<=range*range;
    Some((!hinted,after,travel,post))
}

/// Only an observed, outlying asset location supplied by the host can
/// contribute this control value. Count distinct anchors, not nearby actors.
pub fn asset_value(post:Cell,anchors:&[Cell])->u64{
    (anchors.iter().filter(|&&at|distance(at,post)<=6).take(3).count() as u64)*220
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn immediate_protection_precedes_economy_and_ordinary_contact(){
        assert_eq!(contact(true,true,true,true),Some(Contact::Protect));
        assert_eq!(contact(false,true,true,true),Some(Contact::Assist));
        assert_eq!(contact(false,false,true,true),Some(Contact::Economy));
        assert_eq!(contact(false,false,false,true),Some(Contact::Field));
        assert_eq!(contact(false,false,false,false),None);
    }
    #[test]fn short_step_prefers_geometric_weapon_window_without_target_entry(){
        let from=(4,5);let target=(16,5);
        let a=step_rank(from,(11,5),target,5,0).unwrap();
        let b=step_rank(from,(10,5),target,5,0).unwrap();
        assert!(a<b);
        assert!(step_rank(from,target,target,5,0).is_none());
        assert!(step_rank(from,(15,5),target,5,0).is_none());
        assert!(step_rank(from,(5,5),target,5,0).is_none());
        assert!(step_rank(from,(12,5),target,5,5).is_none());
    }
    #[test]fn asset_control_requires_proximity_and_has_bounded_value(){
        assert_eq!(asset_value((10,10),&[(30,30)]),0);
        assert_eq!(asset_value((10,10),&[(14,10),(8,10)]),440);
        assert_eq!(asset_value((10,10),&[(14,10),(8,10),(10,11),(10,12)]),660);
    }
}
