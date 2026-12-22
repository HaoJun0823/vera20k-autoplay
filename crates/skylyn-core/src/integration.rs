//! Final cross-layer coordination policy. Inputs are host observations;
//! never a purchase grant or a native command.
pub const MIN_GARRISON:usize=3;

/// Opening a fresh exposed seat is a group action. Installed soldiers
/// are actual own occupants, not planned/pending entries. A partially
/// filled building can be reinforced but a lone pioneer is not a rush.
pub fn garrison_ready(installed:usize,staged:usize,room:usize,mobile_after:usize)->bool{
    room>0&&staged>0&&staged<=room&&installed.saturating_add(staged)>=MIN_GARRISON
        &&mobile_after>=2
}

/// A verified quiet valuable post may be established by one body. Exposed
/// posts retain the original minimum; both cases keep mobile reserve.
pub fn garrison_ready_for_value(installed:usize,staged:usize,room:usize,mobile_after:usize,quiet:bool)->bool{
    if quiet{room>0&&staged>0&&staged<=room&&mobile_after>=2}
    else{garrison_ready(installed,staged,room,mobile_after)}
}

/// Additional seats require multiple useful current targets and enough
/// spare mobile stock. Never force a fourth entrant just for empty capacity.
pub fn garrison_additions(installed:usize,room:usize,staged:usize,mobile:usize,contacts:usize)->usize{
    garrison_additions_for_value(installed,room,staged,mobile,contacts,false)
}
/// A positive strategic terrain-value quote can establish a quiet cover
/// position before contact. Do not fabricate a hostile contact to do it.
pub fn garrison_additions_for_value(installed:usize,room:usize,staged:usize,mobile:usize,
    contacts:usize,quiet_control:bool)->usize{
    if contacts==0&&!quiet_control{return 0;}
    let available=staged.min(room).min(mobile.saturating_sub(2));
    let minimum=if contacts==0&&quiet_control{usize::from(installed==0)}else{MIN_GARRISON.saturating_sub(installed)};
    if available<minimum{return 0;}
    let desired=if contacts>=2&&mobile.saturating_sub(4usize.saturating_sub(installed))>=3{4}else{MIN_GARRISON};
    desired.saturating_sub(installed).min(available)
}

/// An asset-only quiet outpost is a light stock-only foothold, not a
/// reason to fill every available seat. Mineral and current-contact
/// commitments preserve their existing size policies.
pub fn garrison_control_additions(installed:usize,room:usize,staged:usize,mobile:usize,
    contacts:usize,mineral:bool,protected_assets:usize)->usize{
    let n=garrison_additions_for_value(installed,room,staged,mobile,contacts,mineral||protected_assets>0);
    if contacts==0&&!mineral&&protected_assets>0{n.min(1usize.saturating_sub(installed))}else{n}
}

/// AP097: quiet cover opens one seat at a time. An exposed commitment
/// remains a cohort, while surplus seats cannot consume the mobile reserve.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum GarrisonEntry { QuietSingle, QuietBatch, Cohort }
pub fn garrison_entry(installed:usize,room:usize,staged:usize,mobile:usize,
    contacts:usize,mineral:bool,assets:usize,traffic:usize,local_screen:usize)
    ->Option<(usize,GarrisonEntry)>{
    let reserve=mobile.div_ceil(4).max(2);
    let free=staged.min(room).min(mobile.saturating_sub(reserve));
    if free==0{return None;}
    if contacts==0{
        let desired=if mineral{3}else if assets>0||traffic>=2{1}else{0};
        return (installed<desired).then_some((1,GarrisonEntry::QuietSingle));
    }
    let budget=mobile.saturating_sub(reserve.saturating_sub(2));
    let mut n=garrison_additions(installed,room,staged,budget,contacts);
    if local_screen==0{n=n.min(MIN_GARRISON.saturating_sub(installed));}
    (n>0&&installed.saturating_add(n)>=MIN_GARRISON).then_some((n,GarrisonEntry::Cohort))
}

/// AP118: capacity is a native building property, not a global quota.
/// Only valuable cover consumes mobile stock; keep a field reserve. Small
/// exposed buildings can be filled atomically without an impossible trio.
pub fn garrison_capacity_entry(installed:usize,room:usize,staged:usize,mobile:usize,
    contacts:usize,mineral:bool,assets:usize,traffic:usize,local_screen:usize)
    ->Option<(usize,GarrisonEntry)>{
    let capacity=installed.saturating_add(room);
    let reserve=mobile.div_ceil(4).max(2);
    let free=staged.min(room).min(mobile.saturating_sub(reserve));
    if free==0{return None;}
    let minimum=capacity.min(3);
    if contacts==0{
        let desired=if mineral{capacity}else if assets>0||traffic>=2{
            assets.saturating_mul(2).max(traffic/2).max(1).min(capacity)
        }else{0};
        let n=desired.saturating_sub(installed).min(free);
        if n==0{return None;}
        return Some((n,if n==1{GarrisonEntry::QuietSingle}else{GarrisonEntry::QuietBatch}));
    }
    let desired=if local_screen==0{minimum}else{
        minimum.max(contacts.saturating_mul(2).saturating_add(1)).min(capacity)
    };
    let n=desired.saturating_sub(installed).min(free);
    // Commit only the necessary initial exposed cohort as one atomic
    // batch, then reinforce against actual installed seats. A ten-seat
    // fort never requires ten new native orders in a single frame.
    let tranche=n.min(minimum.saturating_sub(installed).max(1));
    (tranche>0&&installed.saturating_add(tranche)>=minimum).then_some((tranche,GarrisonEntry::Cohort))
}

/// AP119: an unactivated neutral structure has option value in its unused
/// seats. Activating it is irreversible for this quote: it can attract
/// clearance fire. This is a conservative opportunity cost, not a prediction
/// of an opponent's knowledge or an extra source of native stock.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct GarrisonOption {
    pub filled:usize,pub unused:usize,pub realized:u64,pub latent:u64,
    pub activation_cost:u64,pub net:i128,
}
pub fn garrison_option(capacity:usize,installed:usize,commit:usize,
    per_seat:u64,neutral:bool,prospective:bool)->GarrisonOption{
    let filled=installed.saturating_add(commit).min(capacity);
    let unused=capacity.saturating_sub(filled);
    let actual=per_seat.saturating_mul(installed.min(filled) as u64);
    let additional=per_seat.saturating_mul(filled.saturating_sub(installed) as u64);
    // Discount only speculative new stock, not installed native occupants.
    let realized=actual.saturating_add(if prospective{
        (u128::from(additional)*3/4) as u64
    }else{additional});
    let latent=per_seat.saturating_mul(unused as u64);
    // Convex unused-capacity exposure penalty, zero on occupied/owned sites.
    let activation_cost=if neutral&&installed==0&&capacity>0&&commit>0{
        ((u128::from(latent)*(unused as u128))/(2*(capacity as u128))) as u64
    }else{0};
    GarrisonOption{filled,unused,realized,latent,activation_cost,
        net:i128::from(realized)-i128::from(activation_cost)}
}

/// Final quiet order filter: allow valid multi-seat batches on a site
/// that does not require an atomic initial opening.
pub fn quiet_garrison_batch(room:usize,installed:usize,requests:usize,neutral:bool)->bool{
    requests>0&&requests<=room&&!(neutral&&installed==0
        &&garrison_option(room,0,1,100,true,false).net<=0)
}

#[cfg(test)]
mod ap119_option_tests{
    use super::*;
    #[test]fn preserve_large_neutral_option_until_stock_exists(){
        let small=garrison_option(3,0,1,600,true,false);
        let large=garrison_option(10,0,1,600,true,false);
        assert!(small.net>0&&large.net<0);
        assert!(garrison_option(10,0,8,600,true,false).net>
            garrison_option(3,0,3,600,true,false).net);
        assert_eq!(garrison_option(10,1,1,600,true,false).activation_cost,0);
        assert_eq!(garrison_option(10,0,1,600,false,false).activation_cost,0);
        assert_eq!(garrison_option(1,0,100,600,true,false).filled,1);
        assert_eq!(garrison_option(0,0,1,600,true,false).net,0);
        assert!(garrison_option(10,0,1,600,true,true).net<large.net);
        assert!(garrison_option(3,0,1,600,true,true).net>0);
    }
    #[test]fn quiet_batch_final_gate_matches_native_room_and_option(){
        assert!(quiet_garrison_batch(3,0,2,true));
        assert!(!quiet_garrison_batch(10,0,8,true));
        assert!(quiet_garrison_batch(7,3,5,true));
        assert!(!quiet_garrison_batch(2,3,3,true));
        assert!(!quiet_garrison_batch(3,0,0,false));
    }
}

#[cfg(test)]
mod ap118_capacity_tests{
    use super::*;
    #[test]fn native_capacity_and_mobile_reserve(){
        for room in [1,5,10]{
            let (n,_)=garrison_capacity_entry(0,room,12,20,0,true,0,0,0).unwrap();
            assert_eq!(n,room);
        }
        assert_eq!(garrison_capacity_entry(0,1,1,4,1,false,0,0,0),Some((1,GarrisonEntry::Cohort)));
        assert_eq!(garrison_capacity_entry(0,10,10,4,2,false,0,0,2),None);
        assert_eq!(garrison_capacity_entry(0,10,10,20,0,false,0,0,0),None);
        assert_eq!(garrison_capacity_entry(4,1,8,12,0,true,0,0,0),Some((1,GarrisonEntry::QuietSingle)));
    }
}

/// A quiet reserve recall is not an order or permission to exit into fire.
pub fn garrison_release_due(worn:bool,valuable:bool,recent_contact:bool,
    installed_age:u64,quiet:bool,mobile_shortage:bool)->bool{
    quiet&&installed_age>=900&&!recent_contact&&(worn||(!valuable&&mobile_shortage)
        ||(!valuable&&installed_age>=1800))
}

/// For optional transport, no generic combat departure based on raw cargo
/// count. A mission must already have an exact authority and a useful
/// observed manifest. Rescue/return is not a new offensive departure.
pub fn ferry_departure(authorized:bool,planned:usize,boarded:usize,
    specialist:bool,local_support:usize)->bool{
    authorized&&planned>0&&boarded==planned&&(specialist||boarded>=3&&local_support>=2)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn ap034_garrison_needs_real_group_and_mobile_floor(){
        assert!(!garrison_ready(0,1,6,4));
        assert!(!garrison_ready(0,3,6,1));
        assert!(garrison_ready(0,3,6,2));
        assert!(garrison_ready(2,1,3,2));
        assert!(!garrison_ready(1,3,2,8));
    }
    #[test]fn ap049_more_seats_require_more_utility(){
        assert_eq!(garrison_additions(0,6,5,8,1),3);
        assert_eq!(garrison_additions(0,6,5,8,2),4);
        assert_eq!(garrison_additions(0,6,5,5,2),3);
        assert_eq!(garrison_additions(0,6,2,8,2),0);
        assert_eq!(garrison_additions(3,3,2,6,2),1);
        assert_eq!(garrison_additions(3,3,2,6,0),0);
        assert_eq!(garrison_additions_for_value(0,6,3,5,0,true),3);
        assert_eq!(garrison_additions_for_value(0,6,2,5,0,true),2);
        assert_eq!(garrison_additions_for_value(0,6,3,4,0,true),2);
        assert_eq!(garrison_additions_for_value(3,6,3,8,0,true),0);
    }
    #[test]fn ap078_quiet_foothold_uses_existing_stock_without_exposing_a_lone_pioneer(){
        assert_eq!(garrison_additions_for_value(0,6,1,4,0,true),1);
        assert!(garrison_ready_for_value(0,1,6,3,true));
        assert!(!garrison_ready_for_value(0,1,6,3,false));
        assert!(!garrison_ready_for_value(0,1,6,1,true));
        assert_eq!(garrison_additions_for_value(0,6,1,4,1,true),0);
    }
    #[test]fn ap034_ferry_requires_exact_authority_and_actual_manifest(){
        assert!(!ferry_departure(false,3,3,false,4));
        assert!(!ferry_departure(true,3,2,false,4));
        assert!(!ferry_departure(true,2,2,false,4));
        assert!(ferry_departure(true,3,3,false,2));
        assert!(ferry_departure(true,1,1,true,0));
    }
}

#[cfg(test)]
mod ap081_tests{
    use super::*;
    #[test]fn quiet_asset_foothold_does_not_fill_the_billet_or_spend_the_mobile_floor(){
        assert_eq!(garrison_control_additions(0,6,4,6,0,false,1),1);
        assert_eq!(garrison_control_additions(1,5,4,6,0,false,1),0);
        assert_eq!(garrison_control_additions(0,6,4,2,0,false,1),0);
        assert_eq!(garrison_control_additions(0,6,4,6,0,true,1),3);
        assert_eq!(garrison_control_additions(0,6,1,6,1,false,1),0);
    }
}

#[cfg(test)]
mod ap097_tests{
    use super::*;
    #[test]fn single_quiet_is_distinct_from_exposed_cohort(){
        assert_eq!(garrison_entry(0,6,1,4,0,false,1,0,0),Some((1,GarrisonEntry::QuietSingle)));
        assert_eq!(garrison_entry(1,5,4,8,0,true,0,0,0),Some((1,GarrisonEntry::QuietSingle)));
        assert_eq!(garrison_entry(0,6,2,6,1,false,1,0,0),None);
        assert_eq!(garrison_entry(0,6,4,8,2,false,0,0,0),Some((3,GarrisonEntry::Cohort)));
        assert_eq!(garrison_entry(0,6,4,8,2,false,0,0,2),Some((4,GarrisonEntry::Cohort)));
    }
    #[test]fn traffic_must_be_witnessed_and_reserve_preserved(){
        assert_eq!(garrison_entry(0,6,4,8,0,false,0,1,0),None);
        assert_eq!(garrison_entry(0,6,4,8,0,false,0,2,0),Some((1,GarrisonEntry::QuietSingle)));
        assert_eq!(garrison_entry(0,6,1,2,0,true,1,2,0),None);
        assert_eq!(garrison_entry(1,6,4,8,0,false,0,2,0),None);
    }
    #[test]fn release_hysteresis_and_usefulness(){
        assert!(!garrison_release_due(false,false,false,899,true,true));
        assert!(garrison_release_due(false,false,false,900,true,true));
        assert!(!garrison_release_due(false,true,false,3000,true,true));
        assert!(!garrison_release_due(true,false,true,3000,true,true));
        assert!(!garrison_release_due(true,false,false,3000,false,true));
        assert!(garrison_release_due(false,false,false,1800,true,false));
    }
}
