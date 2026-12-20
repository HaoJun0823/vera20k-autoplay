//! AP045: portable mining observations and investment evidence.
//! This module owns no actor, native mission, reservation or production order.
//! Time is simulation ticks; cargo is bales, NEVER credits.
pub type Cell=(u16,u16);
const SAMPLE_GAP:u64=15;
const IDLE_TERM:u64=60;
const STALL_TERM:u64=900;
const EFFECT_TERM:u64=1800;
const RECEIPT_TERM:u64=2700;
const RETRY_TERM:u64=450;
const FAILED_TERM:u64=1200;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Activity { Unknown, Idle, Transit, Outbound, Collect, Return, Queue, Dock, Suspended }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Diagnosis {
    Unknown, Sampling, Idle, Transit, Outbound, Collect, Return, Queue, Dock,
    StalledTransit, StalledOutbound, StalledCollect, StalledReturn, StalledDock, Suspended, NoRoute,
}
impl Diagnosis {
    pub fn blocked(self)->bool{
        matches!(self,Self::Idle|Self::StalledTransit|Self::StalledOutbound|Self::StalledCollect|
            Self::StalledReturn|Self::StalledDock|Self::Suspended|Self::NoRoute)
    }
    pub fn field_stalled(self)->bool{matches!(self,Self::StalledOutbound|Self::StalledCollect)}
    pub fn retryable(self)->bool{matches!(self,Self::Idle|Self::StalledTransit|Self::StalledOutbound|
        Self::StalledCollect|Self::StalledReturn)}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Sample{
    pub tick:u64,pub cell:Cell,pub cargo:Option<u32>,pub activity:Activity,
    /// The currently observed destination, NOT the last requested one.
    pub target:Option<Cell>,
}

fn distance(a:Cell,b:Cell)->u16{a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))}

#[derive(Clone,Debug)]
pub struct Watch {
    last:Sample,
    since:u64,
    effect:u64,
    progress:u64,
    physical_progress:bool,
    // Distance-based slack for a long native leg, never a precise ETA.
    route_slack:u64,
    leg:Option<(Cell,u16)>,
    delivery:Option<u64>,
    collected:u32,
    unloaded:u32,
    unexplained:u32,
    retry_until:u64,
    no_route_until:u64,
    scanned_without_effect:bool,
    scan_bays:[Option<u64>;3],
    failed:[Option<(Cell,u64)>;3],
    failed_cursor:usize,
}
impl Watch {
    pub fn new(s:Sample)->Self{
        Self{last:s,since:s.tick,effect:s.tick,progress:s.tick,physical_progress:false,
            route_slack:s.target.map_or(0,|p|u64::from(distance(s.cell,p))*30).min(1800),
            leg:s.target.map(|at|(at,distance(s.cell,at))),delivery:None,
            collected:0,unloaded:0,unexplained:0,retry_until:0,no_route_until:0,scanned_without_effect:false,scan_bays:[None;3],
            failed:[None;3],failed_cursor:0}
    }
    pub fn observe(&mut self,s:Sample){
        let before=self.last;
        if s.tick<before.tick{*self=Self::new(s);return;}
        if s.tick==before.tick{return;}
        if s.tick-before.tick>SAMPLE_GAP||s.cargo.is_none()||before.cargo.is_none(){
            // A gap could hide an unload, loss, transformation or human order.
            // Start a new witness; do not report a delta across it.
            let retry=self.retry_until;
            let failed=self.failed;
            let cursor=self.failed_cursor;
            let scanned=self.scanned_without_effect;let scan_bays=self.scan_bays;
            *self=Self::new(s);
            self.retry_until=retry;self.failed=failed;self.failed_cursor=cursor;
            self.scanned_without_effect=scanned;self.scan_bays=scan_bays;
            return;
        }
        if s.activity!=before.activity {self.since=s.tick;}
        if let (Some(old),Some(new))=(before.cargo,s.cargo){
            if new>old{
                self.collected=self.collected.saturating_add(new-old);
                self.physical_progress=true;
                self.effect=s.tick;self.progress=s.tick;self.no_route_until=0;
                self.route_slack=0;self.scanned_without_effect=false;self.scan_bays=[None;3];
                self.failed=[None;3];
            }else if new<old{
                if matches!(before.activity,Activity::Dock)||matches!(s.activity,Activity::Dock){
                    self.unloaded=self.unloaded.saturating_add(old-new);
                    self.delivery=Some(s.tick);
                    self.effect=s.tick;self.progress=s.tick;self.no_route_until=0;
                    self.route_slack=0;self.scanned_without_effect=false;self.scan_bays=[None;3];
                    self.failed=[None;3];
                }else{
                    self.unexplained=self.unexplained.saturating_add(old-new);
                }
            }
        }
        // Merely receiving a target, changing cursor, or going in circles
        // isn't progress. Only a new best distance on a stable leg renews
        // the movement clock; a separate no-effect bound limits detours.
        if let Some(at)=s.target{
            let d=distance(s.cell,at);
            if let Some((old,best))=self.leg{
                if old==at&&d<best{
                    self.physical_progress=true;
                    self.progress=s.tick;
                    self.route_slack=self.route_slack.max((u64::from(best)*30).min(1800));
                    self.leg=Some((at,d));
                }else if old!=at{self.leg=Some((at,d));}
            }else{self.leg=Some((at,d));}
        }else{self.leg=None;}
        // A safety suspension is not a productive leg or a failure. Allow
        // one observation window on resumption, without inventing delivery.
        if before.activity==Activity::Suspended&&s.activity!=Activity::Suspended{
            self.effect=s.tick;self.progress=s.tick;self.since=s.tick;self.route_slack=0;self.physical_progress=false;
        }
        self.last=s;
    }
    pub fn diagnosis(&self,now:u64)->Diagnosis{
        if self.last.cargo.is_none()||now.saturating_sub(self.last.tick)>SAMPLE_GAP{
            return Diagnosis::Unknown;
        }
        let idle=now.saturating_sub(self.since)>=IDLE_TERM;
        let stopped=now.saturating_sub(self.progress)>=STALL_TERM
            ||now.saturating_sub(self.effect)>=EFFECT_TERM.saturating_add(self.route_slack);
        let no_effect=now.saturating_sub(self.effect)>=STALL_TERM;
        match self.last.activity{
            Activity::Unknown=>Diagnosis::Unknown,
            Activity::Suspended=>Diagnosis::Suspended,
            // Never interrupt a native dock, even if its income is stalled.
            Activity::Dock=>if no_effect&&now.saturating_sub(self.since)>=STALL_TERM{
                Diagnosis::StalledDock}else{Diagnosis::Dock},
            Activity::Queue=>if stopped&&now.saturating_sub(self.since)>=EFFECT_TERM{
                Diagnosis::StalledDock}else{Diagnosis::Queue},
            _ if now<self.no_route_until=>Diagnosis::NoRoute,
            Activity::Idle=>if idle{Diagnosis::Idle}else{Diagnosis::Sampling},
            Activity::Transit=>if stopped{Diagnosis::StalledTransit}else{Diagnosis::Transit},
            Activity::Outbound=>if stopped{Diagnosis::StalledOutbound}else{Diagnosis::Outbound},
            Activity::Collect=>if stopped||no_effect{Diagnosis::StalledCollect}else{Diagnosis::Collect},
            Activity::Return=>if stopped{Diagnosis::StalledReturn}else{Diagnosis::Return},
        }
    }
    pub fn sample(&self)->Sample{self.last}
    pub fn due(&self,now:u64)->bool{
        now>=self.retry_until&&self.diagnosis(now).retryable()
    }
    pub fn delivered_recently(&self,now:u64)->bool{
        now.saturating_sub(self.last.tick)<=SAMPLE_GAP&&self.delivery.is_some_and(|at|
            now.saturating_sub(at)<=RECEIPT_TERM)
    }
    pub fn totals(&self)->(u32,u32,u32){(self.collected,self.unloaded,self.unexplained)}
    pub fn failed_near(&self,now:u64,at:Cell)->bool{
        self.failed.iter().flatten().any(|&(bad,end)|now<end&&distance(bad,at)<=2)
    }
    /// A live first mining trip is not a delivered load, but can justify
    /// protecting actual current capital while the native cycle finishes.
    /// Cursor changes, idle observation, and a proposed command never count.
    pub fn startup_progress(&self,now:u64)->bool{
        self.physical_progress&&now.saturating_sub(self.last.tick)<=30
            &&now.saturating_sub(self.progress)<=180
            &&matches!(self.diagnosis(now),Diagnosis::Outbound|Diagnosis::Collect|Diagnosis::Return|Diagnosis::Dock)
    }
    /// Only real observed failure may blacklist a field. Rejected requests
    /// are not route evidence; mere acceptance does not clear a failure.
    pub fn scan_available(&self)->bool{!self.scanned_without_effect}
    /// A materially different compatible service berth permits another
    /// bounded native-first probe. Repeatedly switching A/B/A is not a
    /// new route witness. Actual cargo progress resets the budget.
    pub fn scan_available_for(&self,bay:u64)->bool{
        self.scan_available()||self.scan_bays.iter().any(Option::is_some)
            &&!self.scan_bays.contains(&Some(bay))&&self.scan_bays.contains(&None)
    }
    pub fn attempted_at_bay(&mut self,now:u64,failed_field:Option<Cell>,bay:Option<u64>){
        self.attempted(now,failed_field,bay.is_some());
        if let Some(bay)=bay{
            if !self.scan_bays.contains(&Some(bay)){
                if let Some(slot)=self.scan_bays.iter_mut().find(|b|b.is_none()){*slot=Some(bay);}
            }
        }
    }
    pub fn attempted(&mut self,now:u64,failed_field:Option<Cell>,native_scan:bool){
        self.remember_failure(now,failed_field);
        self.scanned_without_effect|=native_scan;
        // A native restart gets a short observation window. Explicit
        // reroutes retain the longer anti-churn cooldown.
        self.retry_until=now.saturating_add(if native_scan{180}else{RETRY_TERM});
    }
    fn remember_failure(&mut self,now:u64,field:Option<Cell>){
        if let Some(at)=field{
            self.failed[self.failed_cursor]=Some((at,now.saturating_add(FAILED_TERM)));
            self.failed_cursor=(self.failed_cursor+1)%self.failed.len();
        }
    }
    pub fn refused(&mut self,now:u64){self.retry_until=now.saturating_add(60);}
    pub fn no_route(&mut self,now:u64,failed_field:Option<Cell>){
        self.remember_failure(now,failed_field);
        // This is a local query result, not an executed order. Reassess
        // without spinning every sample or resetting the work clock.
        self.no_route_until=now.saturating_add(150);
        self.retry_until=self.no_route_until;
    }
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Fleet{
    pub workers:u32,pub observed:u32,pub delivery_recent:u32,pub blocked:u32,
    pub unknown:u32,pub queued:u32,pub docking:u32,pub healthy_receipts:u32,
}
impl Fleet {
    pub fn add(&mut self,watch:&Watch,now:u64){
        self.workers+=1;
        let d=watch.diagnosis(now);
        if matches!(d,Diagnosis::Unknown|Diagnosis::Sampling|Diagnosis::Transit){
            self.unknown+=1;
        }else{self.observed+=1;}
        self.blocked+=u32::from(d.blocked());
        self.queued+=u32::from(d==Diagnosis::Queue);
        self.docking+=u32::from(matches!(d,Diagnosis::Dock|Diagnosis::StalledDock));
        let delivered=watch.delivered_recently(now);
        self.delivery_recent+=u32::from(delivered);
        self.healthy_receipts+=u32::from(delivered&&!d.blocked()
            &&!matches!(d,Diagnosis::Unknown|Diagnosis::Sampling|Diagnosis::Transit));
    }
    pub fn sustainable(&self)->bool{
        self.workers>0&&self.delivery_recent>0&&self.blocked==0&&self.unknown==0
            &&self.observed==self.workers
    }
    /// First worker is recovery, not an optional investment. A healthy
    /// service queue suggests a bay bottleneck instead of more trucks.
    pub fn more_workers(&self)->bool{
        self.workers==0||self.sustainable()&&self.queued==0
            &&self.delivery_recent==self.workers
    }
    pub fn more_bays(&self,sustained_queue:bool)->bool{
        self.sustainable()&&self.workers>=2&&self.queued>0&&sustained_queue
    }
}

/// Best projected service leg, not a binding dock reservation.
/// Geometric distance is not native ETA and load is a current witness.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Bay<K>{pub id:K,pub distance:u32,pub customers:u32}
impl<K:Copy+Ord> Bay<K>{
    pub fn cost(self)->u32{self.distance.saturating_add(self.customers.min(8)*8)}
}
pub fn choose_bay<K:Copy+Ord>(bays:impl Iterator<Item=Bay<K>>)->Option<Bay<K>>{
    bays.min_by_key(|b|(b.cost(),b.distance,b.id))
}

#[cfg(test)]
mod tests{
    use super::*;
    fn s(tick:u64,cell:Cell,cargo:u32,activity:Activity,target:Option<Cell>)->Sample{
        Sample{tick,cell,cargo:Some(cargo),activity,target}
    }
    #[test]
    fn ap052_startup_needs_recent_physical_progress_not_a_cursor(){
        let mut w=Watch::new(s(0,(0,0),0,Activity::Outbound,Some((20,0))));
        assert!(!w.startup_progress(0));
        w.observe(s(15,(0,0),0,Activity::Outbound,Some((20,0))));
        assert!(!w.startup_progress(15));
        w.observe(s(30,(1,0),0,Activity::Outbound,Some((20,0))));
        assert!(w.startup_progress(30));
        assert!(!w.delivered_recently(30));
        w.observe(s(45,(1,0),0,Activity::Suspended,None));
        assert!(!w.startup_progress(45));
        w.observe(s(60,(1,0),0,Activity::Outbound,Some((20,0))));
        assert!(!w.startup_progress(60));
    }
    #[test]
    fn loop_and_changing_targets_are_not_income(){
        let mut w=Watch::new(s(0,(0,0),0,Activity::Outbound,Some((20,0))));
        for t in (15..=1800).step_by(15){
            w.observe(s(t,((t/15%7) as u16,1),0,Activity::Outbound,
                Some((20+(t/15%3) as u16,0))));
        }
        assert_eq!(w.diagnosis(1800),Diagnosis::StalledOutbound);
        assert!(w.due(1800));
        w.attempted(1800,Some((20,0)),false);
        assert!(w.failed_near(1801,(21,0)));
        assert!(!w.due(1801));
        assert_eq!(w.totals(),(0,0,0));
    }
    #[test]
    fn native_docking_never_restarted_even_when_stalled(){
        let mut w=Watch::new(s(0,(0,0),10,Activity::Dock,None));
        for t in (15..=900).step_by(15){w.observe(s(t,(0,0),10,Activity::Dock,None));}
        assert_eq!(w.diagnosis(900),Diagnosis::StalledDock);assert!(!w.due(900));
        w.observe(s(915,(0,0),9,Activity::Dock,None));
        assert!(w.delivered_recently(915));assert_eq!(w.totals(),(0,1,0));
        assert_eq!(w.diagnosis(915),Diagnosis::Dock);
    }
    #[test]
    fn collection_loss_and_delivery_are_distinct(){
        let mut w=Watch::new(s(0,(0,0),1,Activity::Collect,None));
        w.observe(s(15,(0,0),3,Activity::Collect,None));
        w.observe(s(30,(0,0),2,Activity::Return,None));
        assert_eq!(w.totals(),(2,0,1));assert!(!w.delivered_recently(30));
        w.observe(s(45,(0,0),0,Activity::Dock,None));
        assert!(w.delivered_recently(45));assert_eq!(w.totals(),(2,2,1));
        w.observe(s(120,(0,0),0,Activity::Idle,None));
        assert!(!w.delivered_recently(120));assert_eq!(w.totals(),(0,0,0));
    }
    #[test]
    fn one_idle_worker_is_not_optional_capacity(){
        let mut w=Watch::new(s(0,(0,0),0,Activity::Idle,None));
        for t in (15..=150).step_by(15){w.observe(s(t,(0,0),0,Activity::Idle,None));}
        let mut f=Fleet::default();assert!(f.more_workers());
        f.add(&w,150);assert!(!f.more_workers());assert_eq!(f.blocked,1);
        assert!(w.due(150));
        w.no_route(150,None);assert_eq!(w.diagnosis(150),Diagnosis::NoRoute);
        assert!(!w.due(165));
    }
    #[test]
    fn queue_is_bay_not_truck_demand(){
        let mut w=Watch::new(s(0,(0,0),4,Activity::Dock,None));
        w.observe(s(15,(0,0),0,Activity::Dock,None));
        let q=Watch::new(s(15,(2,0),5,Activity::Queue,None));
        let mut f=Fleet::default();f.add(&w,15);f.add(&q,15);
        assert!(!f.more_workers());assert!(!f.more_bays(false));assert!(f.more_bays(true));
        let bays=[Bay{id:3,distance:3,customers:2},Bay{id:4,distance:9,customers:0}];
        assert_eq!(choose_bay(bays.into_iter()).unwrap().id,4);
    }
    #[test]
    fn native_transit_is_not_idle_or_confirmed_income(){
        let mut w=Watch::new(s(0,(0,0),0,Activity::Transit,Some((10,0))));
        for t in (15..=150).step_by(15){w.observe(s(t,(t as u16/30,0),0,Activity::Transit,Some((10,0))));}
        assert_eq!(w.diagnosis(150),Diagnosis::Transit);assert!(!w.due(150));
        let mut f=Fleet::default();f.add(&w,150);assert_eq!(f.unknown,1);
        for t in (165..=1050).step_by(15){w.observe(s(t,(5,0),0,Activity::Transit,Some((10,0))));}
        assert_eq!(w.diagnosis(1050),Diagnosis::StalledTransit);assert!(w.due(1050));
    }
    #[test]
    fn blind_native_scan_is_not_repeated_without_effect(){
        let mut w=Watch::new(s(0,(0,0),0,Activity::Idle,None));
        assert!(w.scan_available());w.attempted(0,None,true);
        assert!(!w.scan_available());
        w.observe(s(15,(0,0),1,Activity::Collect,None));
        assert!(w.scan_available());
    }
    #[test]
    fn newer_worker_must_show_delivery_before_next_worker(){
        let mut a=Watch::new(s(0,(0,0),4,Activity::Dock,None));
        a.observe(s(15,(0,0),0,Activity::Dock,None));
        let b=Watch::new(s(15,(2,0),0,Activity::Outbound,Some((5,0))));
        let mut f=Fleet::default();f.add(&a,15);f.add(&b,15);
        assert!(f.sustainable());assert!(!f.more_workers());
        assert_eq!(f.healthy_receipts,1);
    }
    #[test]
    fn rejection_cooldown_is_not_a_failed_route_or_effect(){
        let mut w=Watch::new(s(0,(0,0),0,Activity::Idle,None));
        for t in (15..=150).step_by(15){w.observe(s(t,(0,0),0,Activity::Idle,None));}
        w.refused(150);
        assert!(!w.failed_near(150,(0,0)));assert!(!w.due(150));
        for t in (165..=210).step_by(15){w.observe(s(t,(0,0),0,Activity::Idle,None));}
        assert!(w.due(210));assert_eq!(w.totals(),(0,0,0));
    }
    #[test]
    fn unknown_cargo_and_safety_do_not_become_a_failure(){
        let mut w=Watch::new(s(0,(0,0),0,Activity::Suspended,None));
        for t in (15..=1800).step_by(15){w.observe(s(t,(0,0),0,Activity::Suspended,None));}
        assert_eq!(w.diagnosis(1800),Diagnosis::Suspended);assert!(!w.due(1800));
        w.observe(s(1815,(0,0),0,Activity::Idle,None));
        assert_eq!(w.diagnosis(1815),Diagnosis::Sampling);
        w.observe(Sample{cargo:None,..s(1830,(0,0),0,Activity::Idle,None)});
        assert_eq!(w.diagnosis(1830),Diagnosis::Unknown);
    }
}

#[cfg(test)]
#[test]
fn ap068_native_restart_requires_distinct_service_witness(){
    let mut w=Watch::new(Sample{tick:0,cell:(0,0),cargo:Some(0),activity:Activity::Idle,target:None});
    assert!(w.scan_available_for(10));w.attempted_at_bay(0,None,Some(10));
    assert!(!w.scan_available_for(10));
    for tick in (15..=180).step_by(15){w.observe(Sample{tick,cell:(0,0),cargo:Some(0),activity:Activity::Idle,target:None});}
    assert!(w.scan_available_for(11));w.attempted_at_bay(180,None,Some(11));
    assert!(!w.scan_available_for(10));assert!(!w.scan_available_for(11));
    for tick in (195..=360).step_by(15){w.observe(Sample{tick,cell:(0,0),cargo:Some(0),activity:Activity::Idle,target:None});}
    w.attempted_at_bay(360,None,Some(12));assert!(!w.scan_available_for(13));
    w.observe(Sample{tick:375,cell:(0,0),cargo:Some(1),activity:Activity::Collect,target:None});
    assert!(w.scan_available_for(10));
}
