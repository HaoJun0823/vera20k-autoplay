//! Portable observation of weapon activity and net target health.
//! An activity receipt is never evidence of a hit or exclusive attribution.
pub const MAX_SAMPLE_GAP:u64=60;

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum Activity {
    Direct{rearm:Option<i32>,ammo:Option<i32>},
    Missile{target_matched:bool,flight:Vec<u64>,cycle_ticks:u64},
    Unknown,
}
impl Activity {
    pub fn missile_window(&self)->u64{
        match self {
            Self::Missile{cycle_ticks,..}=>cycle_ticks.saturating_mul(2).saturating_add(300).clamp(900,3600),
            _=>900,
        }
    }
}
#[derive(Debug,Clone)]
pub struct Sample{pub tick:u64,pub activity:Activity}
impl Sample{
    /// Only consecutive samples for the same actor, duty and target may
    /// be compared. A missile is never counted through the owner's rearm.
    pub fn cycles_since(&self,old:&Self)->u32{
        if self.tick<=old.tick||self.tick-old.tick>MAX_SAMPLE_GAP{return 0;}
        match (&self.activity,&old.activity){
            (Activity::Direct{rearm:a,ammo:b},Activity::Direct{rearm:c,ammo:d})=>
                u32::from((*a).zip(*c).is_some_and(|(a,c)|a>c)
                    ||(*b).zip(*d).is_some_and(|(b,d)|b>=0&&d>=0&&b<d)),
            (Activity::Missile{target_matched:a,flight,..},
             Activity::Missile{target_matched:b,flight:prior,..}) if *a||*b=>
                flight.iter().enumerate().filter(|(i,id)|!prior.contains(id)&&!flight[..*i].contains(id))
                    .count().min(u32::MAX as usize) as u32,
            _=>0,
        }
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Assessment{Waiting,Progress,NoNetEffect,Unconfirmed}
#[derive(Debug,Clone,Copy)]
pub struct Policy{pub window:u64,pub min_cycles:u32,pub review_after:u64}
impl Policy{
    pub const DIRECT:Self=Self{window:450,min_cycles:3,review_after:0};
    pub fn siege(window:u64)->Self{
        Self{window,min_cycles:2,review_after:window.saturating_mul(2)}
    }
}
#[derive(Debug,Clone,Copy)]
pub struct Watch{start:u64,last:u64,hp:i32,cycles:u32}
impl Watch{
    pub fn new(now:u64,hp:i32)->Self{Self{start:now,last:now,hp,cycles:0}}
    pub fn cycles(&self)->u32{self.cycles}
    pub fn observe(&mut self,now:u64,hp:i32,cycles:u32,policy:Policy)->Assessment{
        if hp<=0||now<=self.last{return Assessment::Waiting;}
        if now-self.last>MAX_SAMPLE_GAP{
            *self=Self::new(now,hp);return Assessment::Waiting;
        }
        self.last=now;
        self.cycles=self.cycles.saturating_add(cycles);
        let age=now-self.start;
        if age<policy.window{return Assessment::Waiting;}
        let progress=self.hp.saturating_sub(hp)>1.max(self.hp/50);
        if self.cycles>=policy.min_cycles{
            *self=Self::new(now,hp);
            return if progress{Assessment::Progress}else{Assessment::NoNetEffect};
        }
        // Unconfirmed is a bounded request for a new method, not a claim
        // that the launcher never fired or that its missiles missed.
        if policy.review_after>0&&age>=policy.review_after{
            *self=Self::new(now,hp);return Assessment::Unconfirmed;
        }
        Assessment::Waiting
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn repair_erases_temporary_damage(){
        let mut w=Watch::new(0,1000);
        for t in (15..450).step_by(15){
            assert_eq!(w.observe(t,700,1,Policy::DIRECT),Assessment::Waiting);
        }
        assert_eq!(w.observe(450,1000,1,Policy::DIRECT),Assessment::NoNetEffect);
    }
    #[test]fn genuine_net_progress_is_not_stalemate(){
        let mut w=Watch::new(0,1000);
        for t in (15..450).step_by(15){w.observe(t,1000,1,Policy::DIRECT);}
        assert_eq!(w.observe(450,900,1,Policy::DIRECT),Assessment::Progress);
    }
    #[test]fn interrupted_observation_does_not_inherit_old_evidence(){
        let mut w=Watch::new(0,100);
        w.observe(15,100,9,Policy::DIRECT);
        assert_eq!(w.observe(450,100,9,Policy::DIRECT),Assessment::Waiting);
        assert_eq!(w.cycles(),0);
    }
    #[test]fn quiet_launcher_is_unconfirmed_not_ineffective(){
        let mut w=Watch::new(0,100);
        let p=Policy::siege(900);
        for t in (15..1800).step_by(15){assert_eq!(w.observe(t,100,0,p),Assessment::Waiting);}
        assert_eq!(w.observe(1800,100,0,p),Assessment::Unconfirmed);
    }
    #[test]fn direct_receipts_require_a_fresh_counter_transition(){
        let a=Sample{tick:15,activity:Activity::Direct{rearm:Some(10),ammo:Some(4)}};
        let b=Sample{tick:30,activity:Activity::Direct{rearm:Some(20),ammo:Some(3)}};
        assert_eq!(b.cycles_since(&a),1); // one receipt even with both counters
        assert_eq!(b.cycles_since(&b),0);
        let c=Sample{tick:45,activity:Activity::Direct{rearm:Some(20),ammo:Some(5)}};
        assert_eq!(c.cycles_since(&b),0); // reload is not a shot
    }
    #[test]fn missile_receipts_do_not_use_owner_cooldown_or_recount_child(){
        let sample=|tick,flight:Vec<u64>,matched|Sample{tick,activity:Activity::Missile{
            target_matched:matched,flight,cycle_ticks:300}};
        let a=sample(15,vec![],true);
        let b=sample(30,vec![3],false);
        assert_eq!(b.cycles_since(&a),1);
        assert_eq!(sample(45,vec![3],true).cycles_since(&b),0);
        assert_eq!(sample(150,vec![4],true).cycles_since(&b),0);
        assert_eq!(b.cycles_since(&Sample{tick:15,activity:Activity::Direct{
            rearm:Some(1),ammo:Some(1)}}),0);
    }
}
