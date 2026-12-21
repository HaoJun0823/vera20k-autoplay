//! AP083: local movement evidence, never a native pursuit or actor lease.
use super::formation::{Cell,distance};

/// A scout may close to a currently observed harmless infantry contact by
/// a short coordinate step. Never order entry into the target's actual cell.
pub fn interception_step(from:Cell,post:Cell,target:Cell)->bool{
    let d=distance(post,target);
    let taxi=|a:Cell,b:Cell|u32::from(a.0.abs_diff(b.0))+u32::from(a.1.abs_diff(b.1));
    (1..=2).contains(&d)&&(1..=8).contains(&distance(from,post))
        &&(d,taxi(post,target))<(distance(from,target),taxi(from,target))
}

/// The observed contact is only a direction to watch, never a forecast
/// of its next path or a reason to attack from outside native range.
pub fn watch_approach(site:Cell,post:Cell,contact:Cell)->u16{
    if distance(site,contact)>22||distance(site,post)>6{return 0;}
    distance(site,contact).saturating_sub(distance(post,contact))
}

/// A guard can screen the approach in front of an observed engineer, but
/// stays near the engineer and never enters the actual capture footprint.
/// Gain is relative to the current position, not an invented enemy path.
pub fn escort_screen_gain(from:Cell,post:Cell,anchor:Cell,site:Cell)->Option<u16>{
    let tether=distance(post,anchor);
    let advance=distance(anchor,site).checked_sub(distance(post,site))?;
    if distance(anchor,site)<5||!(2..=5).contains(&tether)
        ||distance(post,site)<2||advance<2||!super::support::tether_step(from,post,anchor){
        return None;
    }
    let prior=distance(anchor,site).saturating_sub(distance(from,site));
    if distance(from,anchor)<=5&&prior>=advance.saturating_sub(1){return None;}
    Some(advance)
}

/// A recently completed post remains a soft exclusion for recurring local
/// patrol. It is not evidence about a hostile or a permanent map blacklist.
pub fn recently_visited(post:Cell,now:u64,history:&[(Cell,u64)])->bool{
    history.iter().any(|&(at,until)|now<until&&distance(at,post)<=4)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn short_intercept_is_not_target_entry_or_long_pursuit(){
        assert!(interception_step((2,4),(8,4),(9,4)));
        assert!(!interception_step((2,4),(9,4),(9,4)));
        assert!(!interception_step((2,4),(12,4),(13,4)));
        assert!(interception_step((8,3),(8,4),(9,4)));
        assert_eq!(watch_approach((10,10),(14,10),(20,10)),4);
        assert_eq!(watch_approach((10,10),(6,10),(20,10)),0);
    }
    #[test]fn escort_moves_ahead_without_occupying_engineer_or_site(){
        assert_eq!(escort_screen_gain((10,9),(14,10),(10,10),(20,10)),Some(4));
        assert_eq!(escort_screen_gain((14,10),(15,10),(10,10),(20,10)),None);
        assert_eq!(escort_screen_gain((10,9),(10,10),(10,10),(20,10)),None);
    }
    #[test]fn prior_patrol_posts_expire(){
        let h=[((5,5),100),((14,5),150)];
        assert!(recently_visited((7,5),90,&h));
        assert!(!recently_visited((7,5),100,&h));
        assert!(recently_visited((15,6),100,&h));
    }
}
