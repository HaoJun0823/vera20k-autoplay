//! AP028 portable temporal and advantage policy. Time is simulation ticks,
//! not wall clock. Inputs are observed facts, not native object handles.

pub const OPENING_TICKS: u64 = 5_400;

pub fn opening(tick: u64, developed_enemy: bool) -> bool {
    tick < OPENING_TICKS && !developed_enemy
}

/// Price and native base construction ticks are independent costs. House
/// and factory modifiers remain with the adapter; no precise ETA is promised.
/// Rate is damage in a 90-tick window, not one-shot weapon damage.
pub fn infantry_value(price: i32, build_ticks: i32, soft_rate: i32, hp: i32) -> i64 {
    if price <= 0 || soft_rate <= 0 { return 0; }
    (i64::from(soft_rate) * 1000 + i64::from(hp.max(0).min(250)) * 60)
        / (i64::from(price)+i64::from(build_ticks.max(0)))
}

/// Pure utility requires actual unmet service demand; a liquid or
/// recurring benefit is valuable without an injured customer.
pub fn public_service_needed(immediate:bool,service:bool,already_served:bool,damaged:bool)->bool {
    immediate || !service || (!already_served && damaged)
}
pub fn capture_window(immediate:bool,hostile:bool,mobile_blockers:usize,engaged_elsewhere:bool)->bool {
    immediate && !hostile && mobile_blockers==1 && engaged_elsewhere
}

/// A real cohort is a majority of the allocated fighters and independently
/// meets the threat-derived strength floor. No single fighting unit can
/// launch an army that is still crossing the map.
pub fn cohort_ready(count:usize, local:usize, minimum:usize, points:i32, required:i32)->bool {
    count>0 && local>=minimum && local>=count.div_ceil(2) && points>=required
}

/// A conservative local investment-risk gate. Threat output and health use
/// identical milli-HP units. Several weak shooters can collectively matter.
pub fn regional_risk(hp:u64, burst:u64, rate:u64, unknown:bool, support:u64, shooters:usize)->bool {
    if hp==0 {return true;}
    if shooters<2 {return false;}
    let pressure=burst.max(rate);
    (pressure.saturating_mul(3)>=hp && support<rate.saturating_mul(2))
        || pressure>=hp || (unknown && support==0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn ap028_opening_has_expiry_and_evidence(){
        assert!(opening(1000,false));assert!(!opening(1000,true));assert!(!opening(5400,false));
        assert!(infantry_value(200,100,30,100)>infantry_value(500,250,35,150));
    }
    #[test] fn ap028_public_service_and_live_capture_window(){
        assert!(public_service_needed(true,true,false,false));
        assert!(!public_service_needed(false,true,false,false));
        assert!(public_service_needed(false,true,false,true));
        assert!(!public_service_needed(false,true,true,true));
        assert!(capture_window(true,false,1,true));
        assert!(!capture_window(true,false,2,true));
        assert!(!capture_window(true,true,1,true));
        assert!(!capture_window(true,false,1,false));
    }
    #[test] fn ap028_cohort_and_local_exchange(){
        assert!(!cohort_ready(8,3,3,500,400));
        assert!(cohort_ready(8,4,3,500,400));
        assert!(regional_risk(400_000,140_000,150_000,false,30_000,5));
        assert!(!regional_risk(400_000,40_000,50_000,false,120_000,5));
    }
}
