//! AP027: bounded combat-value contracts. HP and damage use milli-HP so weak
//! Verses are not rounded away. These forecasts never authorize native orders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fire {
    pub volley: u64,
    pub per90: u64,
    pub unknown: bool,
}

impl Fire {
    /// Independent firing actors, not alternative weapons or garrison ports.
    pub fn plus(self, other: Self) -> Self {
        Self { volley: self.volley.saturating_add(other.volley),
            per90: self.per90.saturating_add(other.per90),
            unknown: self.unknown || other.unknown }
    }
    pub fn damage(self, ticks: u64) -> u64 {
        self.volley.saturating_add(self.per90.saturating_mul(ticks) / 90)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict { Useful, NoEffect, ExcessiveExposure, Unknown }

/// One target, one exposure envelope. Incoming is pessimistic; the outgoing
/// sustained estimate is discounted because aim, movement and misses exist.
/// hp is the durability of the exposed object, not the sum of unrelated allies.
pub fn deployment(own_hp: u64, target_hp: u64, outgoing: Fire, incoming: Fire,
    approach_ticks: u64, horizon: u64) -> Verdict {
    if own_hp == 0 || target_hp == 0 || incoming.unknown { return Verdict::Unknown; }
    if outgoing.per90 == 0 { return if outgoing.unknown { Verdict::Unknown } else { Verdict::NoEffect }; }
    let horizon = horizon.clamp(90, 540);
    // At least a useful fraction of the target's remaining HP, even if it
    // cannot be killed in this window. A single potent gun can be sufficient.
    let useful = (target_hp / 4).max(1000).min(target_hp);
    let time = useful.saturating_mul(90).saturating_mul(100)
        .div_ceil(outgoing.per90.saturating_mul(65).max(1)).max(30);
    if time > horizon { return Verdict::NoEffect; }
    let loss = incoming.damage(approach_ticks.saturating_add(time));
    // Preserve an appreciable health buffer instead of committing to death.
    if loss > own_hp.saturating_mul(45) / 100 { Verdict::ExcessiveExposure }
    else { Verdict::Useful }
}

/// Shared, visible HP evidence. A positive delta is recovery, not evidence
/// of a repair command or its cost. Gaps terminate the evidence window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pressure {
    start: u64,
    last: u64,
    first_hp: u64,
    hp: u64,
    recovered: u64,
    low_since: Option<u64>,
    pub fire: Fire,
    pub contributors: u32,
    pub retry_until: u64,
    pub trial_until: u64,
    pub trial_used: bool,
}
impl Pressure {
    pub fn sample(&mut self, now: u64, hp: u64, fire: Fire, contributors: u32) {
        if self.hp == 0 || now<self.last || now.saturating_sub(self.last)>45 {
            *self = Self {start:now,last:now,first_hp:hp,hp,fire,contributors,..Self::default()};
            return;
        }
        self.recovered=self.recovered.saturating_add(hp.saturating_sub(self.hp));
        self.hp=hp;
        self.last=now;
        self.fire=fire;
        self.contributors=contributors;
        if self.first_hp.saturating_sub(hp)>= (self.first_hp/10).max(1000) {
            let since=*self.low_since.get_or_insert(now);
            if now.saturating_sub(since)>=90 {
                *self=Self {start:now,last:now,first_hp:hp,hp,fire,contributors,..Self::default()};
            }
        }else{self.low_since=None;}
    }
    pub fn last(&self)->u64 { self.last }
    pub fn stalled(&self) -> bool {
        self.contributors>0 && self.last.saturating_sub(self.start)>=450
            && self.first_hp.saturating_sub(self.hp)<(self.first_hp/20).max(1000)
    }

    pub fn recovery90(&self)->u64 {
        self.recovered.saturating_mul(90)/self.last.saturating_sub(self.start).max(90)
    }
    /// Only a bounded concentration trial, with extra independent fire.
    pub fn can_trial(&self, added: Fire, added_actors: u32) -> bool {
        !self.trial_used && added_actors>0 && added.per90>0 &&
        self.fire.plus(added).per90.saturating_mul(65)/100 >
            self.recovery90().saturating_add(self.hp/8)
    }
    /// Already allocated volley is a forecast, not a hit receipt.
    pub fn overallocated(&self, hp: u64, own: Fire) -> bool {
        hp>0 && self.fire.volley.saturating_sub(own.volley) >= hp.saturating_mul(3)/2
    }
}

/// Quality-equivalent stock, not combat orders. Cap every independent
/// body at two equivalents because one unit cannot cover multiple locations.
pub fn coverage_milli(quality:i32,reference:i32,health_permille:i32)->u64 {
    if quality<=0||reference<=0{return 0;}
    (u64::from(quality as u32).saturating_mul(1000)/(reference as u64))
        .min(2000).saturating_mul(health_permille.clamp(0,1000) as u64)/1000
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(rate:u64)->Fire {Fire{volley:rate/3,per90:rate,unknown:false}}
    #[test] fn ap027_coverage_is_quality_and_health_weighted() {
        assert_eq!(coverage_milli(30,100,1000),300);
        assert_eq!(coverage_milli(150,100,500),750);
        assert_eq!(coverage_milli(1000,100,1000),2000);
        assert_eq!(coverage_milli(0,100,1000),0);
    }
    #[test] fn ap027_damage_not_headcount() {
        assert_eq!(deployment(500_000,400_000,f(100_000),f(0),0,450),Verdict::Useful);
        assert_eq!(deployment(500_000,400_000,f(2_000),f(0),0,450),Verdict::NoEffect);
        assert_eq!(deployment(500_000,400_000,f(100_000),f(200_000),60,450),Verdict::ExcessiveExposure);
        assert_eq!(deployment(500_000,400_000,f(100_000),Fire{unknown:true,..f(0)},0,450),Verdict::Unknown);
    }
    #[test] fn ap027_recovery_trial_is_bounded_and_gap_resets() {
        let mut p=Pressure::default();
        for (t,h) in [(1,100_000),(31,95_000),(61,100_000),(91,95_000),(121,100_000)] {
            p.sample(t,h,f(5_000),1);
        }
        assert!(p.recovery90()>0);
        assert!(!p.can_trial(f(1),0));
        assert!(p.can_trial(f(100_000),1));
        p.trial_used=true;
        assert!(!p.can_trial(f(100_000),1));
        p.sample(200,100_000,f(0),0);
        assert_eq!(p.recovery90(),0);
    }
}
