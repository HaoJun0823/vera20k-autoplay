//! L0 local exposure calculations. Neither the route nor risk tolerance is
//! selected here. One segment is a caller's bounded sustained pressure model.
use crate::combat_value::Fire;
use super::time::TickRange;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct DamageRange {
    pub least:u64,
    pub most:u64,
}

/// Same opening-volley + sustained-pressure envelope as the legacy Fire model,
/// but use a wide intermediate and reject unrepresentable totals. Do not use
/// this as an actual damage guarantee or sum the same actor's weapon modes.
pub fn damage(pressure:Fire,ticks:u64)->Option<u64> {
    if pressure.unknown {return None;}
    if ticks==0 {return Some(0);}
    let sustained=u128::from(pressure.per90)*u128::from(ticks)/90;
    u64::try_from(sustained.checked_add(u128::from(pressure.volley))?).ok()
}
pub fn exposure(pressure:Fire,duration:TickRange)->Option<DamageRange> {
    Some(DamageRange{least:damage(pressure,duration.earliest())?,
        most:damage(pressure,duration.latest())?})
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RiskFit { Within, Conditional, Excess, Unknown }

/// The tolerance is explicitly supplied by the authority owning this task.
/// There is no universal engineer/tank suicide threshold in L0.
pub fn risk_fit(loss:Option<DamageRange>,allowed_loss:u64)->RiskFit {
    let Some(loss)=loss else{return RiskFit::Unknown;};
    if loss.least>loss.most {return RiskFit::Unknown;}
    if loss.most<=allowed_loss {RiskFit::Within}
    else if loss.least>allowed_loss {RiskFit::Excess}
    else {RiskFit::Conditional}
}
