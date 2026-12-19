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
    #[test]fn ap034_ferry_requires_exact_authority_and_actual_manifest(){
        assert!(!ferry_departure(false,3,3,false,4));
        assert!(!ferry_departure(true,3,2,false,4));
        assert!(!ferry_departure(true,2,2,false,4));
        assert!(ferry_departure(true,3,3,false,2));
        assert!(ferry_departure(true,1,1,true,0));
    }
}
