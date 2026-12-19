//! AP028 portable temporal and advantage policy. Time is simulation ticks,
//! not wall clock. Inputs are observed facts, not native object handles.

pub const OPENING_TICKS: u64 = 5_400;
pub const MINER_RETRY_TICKS: u64 = 900;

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

#[derive(Clone, Copy, Debug)]
pub struct MinerWatch {
    cell: (u16, u16),
    previous: (u16,u16),
    cargo: u32,
    progress: u64,
    retry: Option<u64>,
}
impl MinerWatch {
    pub fn new(now: u64, cell: (u16,u16), cargo: u32, _phase: u8) -> Self {
        Self {cell,previous:cell,cargo,progress:now,retry:None}
    }
    pub fn observe(&mut self, now: u64, cell: (u16,u16), cargo: u32, _phase:u8) {
        // A mere destination or mission change is not an income receipt.
        // A native phase change alone is also not evidence of movement.
        if cargo != self.cargo {
            self.progress=now;
            self.previous=cell;
            self.cell=cell;
        }else if self.cell.0.abs_diff(cell.0).max(self.cell.1.abs_diff(cell.1))>=2 {
            // A two-post oscillation is not progress. A genuine third
            // position or a changed payload renews the native work clock.
            if cell!=self.previous {self.progress=now;}
            self.previous=self.cell;
            self.cell=cell;
        }
        self.cargo=cargo;
    }
    pub fn due(&self, now:u64, active:bool)->bool {
        self.retry.is_none_or(|at|now.saturating_sub(at)>=450)
            && now.saturating_sub(self.progress)>=if active {MINER_RETRY_TICKS}else{150}
    }
    pub fn attempted(&mut self,now:u64){self.retry=Some(now);}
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
    #[test] fn ap028_miner_native_watch_is_not_a_destination_clock(){
        let mut w=MinerWatch::new(0,(4,4),3,0);
        w.observe(899,(4,5),3,1);assert!(!w.due(899,true));
        w.observe(900,(4,4),3,0);assert!(w.due(900,true));
        w.attempted(900);assert!(!w.due(1000,true));
        w.observe(1350,(4,4),4,1);assert!(!w.due(1500,true));
        w.observe(1400,(6,4),4,1);w.observe(2000,(4,4),4,1);
        w.observe(2300,(6,4),4,1);assert!(w.due(2300,true));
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

#[cfg(test)]
#[test]
fn ap034_idle_miner_is_checked_before_native_active_miner(){
    let mut watch=MinerWatch::new(100,(2,3),0,0);
    assert!(!watch.due(249,false));
    assert!(watch.due(250,false));
    assert!(!watch.due(250,true));
    watch.attempted(250);
    assert!(!watch.due(699,false));
    assert!(watch.due(700,false));
    assert!(watch.due(1000,true));
    watch.observe(1001,(4,3),0,0);
    assert!(!watch.due(1001,false));
}
