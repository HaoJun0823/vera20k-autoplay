//! Advisory early opportunity policy. All prices and witnesses are supplied by
//! L0; these decisions never grant authority or own an engine object.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningEvidence {
    VisibleIncome,
    VisibleUtility,
    /// A public map prior licenses survey, not a capture command.
    PublicSurvey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningDecision {
    Funded,
    NoOpportunity,
    Unsafe,
    UnknownPrice,
    InsufficientSurplus,
}

/// Keep a first income facility and a contingency of the same price, the
/// actual additional power quote and one extra specialist-sized cash cushion.
/// A pending paid/committed facility is not charged twice: its outstanding
/// balance is already in the shared Budget.
pub fn opening_detail_allowance(free: i32, refinery: i32, power: i32,
    refinery_committed: bool) -> Option<i32> {
    if free<0 || refinery<=0 || power<0 {return None;}
    let copies=if refinery_committed {1i64}else{2};
    let reserve=i64::from(refinery)*copies+i64::from(power);
    Some((i64::from(free)-reserve).max(0) as i32)
}

pub fn opening_decision(evidence: Option<OpeningEvidence>, safe:bool, free:i32,
    infantry_line:i32, refinery:i32, extra_power:i32, specialist:i32) -> OpeningDecision {
    if !safe {return OpeningDecision::Unsafe;}
    if evidence.is_none(){return OpeningDecision::NoOpportunity;}
    if infantry_line<=0 || specialist<=0{return OpeningDecision::UnknownPrice;}
    let Some(allowance)=opening_detail_allowance(free,refinery,extra_power,false)
        else{return OpeningDecision::UnknownPrice;};
    // Price of the infantry line, one specialist + one replacement/guard.
    if i64::from(allowance)>=i64::from(infantry_line)+2*i64::from(specialist){
        OpeningDecision::Funded
    }else{OpeningDecision::InsufficientSurplus}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressureKind { LocalIntercept, EconomicRaid }

/// Interception of a compatible approaching specialist is a home defence
/// opportunity, not a raid on an enemy base, and may precede first income.
/// The caller must additionally verify native damage, route, authority,
/// safety envelopes and availability. Full raids keep their home screen.
pub fn pressure_allowed(kind:PressureKind, safe:bool, established_income:bool,
    establishing_income:bool, other_home_screen:usize, distance:i32,
    target_home_distance:i32, actor_home_distance:i32) -> bool {
    if !safe || distance<0 || target_home_distance<0 || actor_home_distance<0{return false;}
    match kind {
        PressureKind::LocalIntercept=>(established_income||establishing_income)
            &&distance<=8 && target_home_distance<=16 && actor_home_distance<=16,
        PressureKind::EconomicRaid=>established_income&&other_home_screen>=2&&distance<=24,
    }
}

/// Only a complete interval with >=2 continuously sampled miners and no
/// cargo changes is evidence against adding another optional worker. Lack
/// of telemetry is unknown. Never suppress the last/second worker recovery.
pub fn stalled_fleet(continuous:usize, progressed:usize, elapsed:u64)->bool {
    elapsed>=600 && continuous>=2 && progressed==0
}

/// Credible early danger distinct from an actual attack-pointer contact.
/// The host must supply a visible hostile, real compatible reach, operational
/// actor and local native engagement. No tactical target authorization.
pub fn approaching_core(distance:i32, reach:i32, aimed:bool, ready:bool)->bool {
    distance>=0 && reach>0 && aimed && !ready && distance<=reach.saturating_add(6)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn ap025_opening_requires_an_opportunity_and_real_surplus(){
        assert_eq!(opening_decision(Some(OpeningEvidence::PublicSurvey),true,10000,500,2000,800,500),OpeningDecision::Funded);
        assert_eq!(opening_decision(None,true,10000,500,2000,0,500),OpeningDecision::NoOpportunity);
        assert_eq!(opening_decision(Some(OpeningEvidence::VisibleIncome),true,4500,500,2000,0,500),OpeningDecision::InsufficientSurplus);
        assert_eq!(opening_decision(Some(OpeningEvidence::VisibleIncome),false,10000,500,2000,0,500),OpeningDecision::Unsafe);
        assert_eq!(opening_decision(Some(OpeningEvidence::VisibleIncome),true,10000,500,0,0,500),OpeningDecision::UnknownPrice);
    }
    #[test] fn ap025_first_income_quote_is_not_double_committed(){
        assert_eq!(opening_detail_allowance(6000,2000,800,false),Some(1200));
        assert_eq!(opening_detail_allowance(4000,2000,800,true),Some(1200));
        assert_eq!(opening_detail_allowance(100,2000,0,true),Some(0));
        assert_eq!(opening_detail_allowance(100,0,0,false),None);
        assert_eq!(opening_detail_allowance(i32::MAX,i32::MAX,0,false),Some(0));
    }
    #[test] fn ap025_intercept_is_local_not_a_raiding_exemption(){
        assert!(pressure_allowed(PressureKind::LocalIntercept,true,false,true,0,5,10,10));
        assert!(!pressure_allowed(PressureKind::LocalIntercept,true,false,true,0,9,10,10));
        assert!(!pressure_allowed(PressureKind::LocalIntercept,true,false,true,0,5,17,10));
        assert!(!pressure_allowed(PressureKind::LocalIntercept,false,false,true,0,5,10,10));
        assert!(!pressure_allowed(PressureKind::EconomicRaid,true,false,true,4,5,10,10));
        assert!(!pressure_allowed(PressureKind::EconomicRaid,true,true,false,1,5,10,10));
        assert!(pressure_allowed(PressureKind::EconomicRaid,true,true,false,2,12,25,20));
    }
    #[test] fn ap025_missing_mining_samples_do_not_prove_stall(){
        assert!(stalled_fleet(2,0,600));
        assert!(!stalled_fleet(1,0,600));
        assert!(!stalled_fleet(2,1,600));
        assert!(!stalled_fleet(2,0,599));
    }
    #[test] fn ap025_core_lead_requires_credible_aim_and_range(){
        assert!(approaching_core(10,5,true,false));
        assert!(!approaching_core(12,5,true,false));
        assert!(!approaching_core(5,0,true,false));
        assert!(!approaching_core(5,5,false,false));
        assert!(!approaching_core(5,5,true,true));
    }
}
