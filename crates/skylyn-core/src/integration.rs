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
