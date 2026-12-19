//! AP043: one bounded local exchange scenario, not a force-points ratio.
//! Health/damage use milli-HP. The adapter supplies observed contacts and
//! conditional positions; the caller supplies tolerance and useful horizon.
//! No engine pointers, strategic target selection, or native order issuance.
use crate::{ActorId,Tick,combat_value::Fire};
use super::risk;

#[derive(Debug,Clone,Copy)]
pub struct Actor{
    pub id:ActorId,
    pub health:u64,
    pub replacement:u64,
    /// Already able to contribute at the present position, not future stock.
    pub ready:bool,
    /// Exact direct-fire model, or explicit unmodeled compatible effect.
    pub outgoing:Fire,
    /// Incomplete route or unknown firing post must remain None.
    pub entry:Option<Entry>,
    /// Conditional current pressure; no actual loss is inferred.
    pub current:Option<Fire>,
}
#[derive(Debug,Clone,Copy)]
pub struct Entry{
    pub pressure:Fire,
    /// Extra exposed approach time, not total travel ETA.
    pub approach:Tick,
    /// Distance proxy for useful staging/target comparison.
    pub distance:u32,
}
#[derive(Debug,Clone,Copy)]
pub struct Policy{
    pub horizon:Tick,
    pub useful_permille:u16,
    pub loss_permille:u16,
    pub uptime_permille:u16,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Verdict{Favorable,Overexposed,NoNetEffect,TooSlow,Uncertain,NoRoute}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Fit{Eligible,Excess,Unknown,Incompatible,Unavailable}
#[derive(Debug,Clone,Copy)]
pub struct Member{
    pub id:ActorId,
    pub fit:Fit,
    pub current_danger:bool,
    pub loss:Option<u64>,
}
#[derive(Debug,Clone)]
pub struct Quote{
    pub verdict:Verdict,
    pub members:Vec<Member>,
    pub modeled_rate:u64,
    pub repair_rate:Option<u64>,
    pub useful_ticks:Option<Tick>,
    pub distance:u32,
    /// Sum of individually exposed replacement value, not expected losses:
    /// hostile guns cannot simultaneously deal full damage to every actor.
    pub value_at_risk:u64,
    pub admitted:usize,
}
impl Quote{
    pub fn eligible(&self,id:ActorId)->bool{
        self.members.iter().any(|m|m.id==id&&m.fit==Fit::Eligible)
    }
    pub fn danger(&self,id:ActorId)->bool{
        self.members.iter().any(|m|m.id==id&&m.current_danger)
    }
}

fn loss(a:&Actor,window:Tick)->Option<u64>{
    let e=a.entry?;
    // Endpoint scenarios are alternative exposure envelopes, not two
    // independently firing copies of the same enemy.
    let post=risk::damage(e.pressure,window.saturating_add(e.approach))?;
    let current=risk::damage(a.current?,e.approach)?;
    Some(post.max(current))
}
fn allowed(a:&Actor,policy:Policy)->u64{
    a.health.saturating_mul(u64::from(policy.loss_permille.min(1000)))/1000
}
fn net_rate(actors:&[Actor],members:&[Member],repair:u64,policy:Policy)->u64{
    let raw=actors.iter().zip(members).filter(|(_,m)|m.fit==Fit::Eligible)
        .fold(0u64,|n,(a,_)|n.saturating_add(a.outgoing.per90));
    (raw.saturating_mul(u64::from(policy.uptime_permille.min(1000)))/1000).saturating_sub(repair)
}
fn ticks_for(amount:u64,rate:u64)->Option<Tick>{
    if rate==0{return None;}
    u64::try_from((u128::from(amount)*90).div_ceil(u128::from(rate))).ok()
}

/// Monotone removal of actors that would take too much individual exposure.
/// Never credit a distant reserve's HP to the front or count one actor twice.
/// As contributors are removed, recompute the time and risk for survivors.
pub fn assess(actors:&[Actor],hp:u64,recovery90:Option<u64>,policy:Policy)->Quote{
    let mut seen=std::collections::BTreeSet::new();
    let mut members:Vec<_>=actors.iter().map(|a|{
        let danger=a.current.and_then(|f|risk::damage(f,90)).is_some_and(|n|n>=a.health/2&&a.health>0);
        let fit=if !seen.insert(a.id)||a.health==0{Fit::Unavailable}
            else if a.entry.is_none()||a.current.is_none(){Fit::Unavailable}
            else if a.outgoing.unknown{Fit::Unknown}
            else if a.outgoing.per90==0{Fit::Incompatible}
            else if a.entry.is_some_and(|e|e.pressure.unknown)||a.current.is_some_and(|f|f.unknown){Fit::Unknown}
            else if loss(a,30).is_none_or(|n|n>allowed(a,policy)){Fit::Excess}
            else{Fit::Eligible};
        Member{id:a.id,fit,current_danger:danger,loss:None}
    }).collect();
    let repair=recovery90.unwrap_or(0);
    let useful=hp.saturating_mul(u64::from(policy.useful_permille.clamp(1,1000)))
        .div_ceil(1000).max(1);
    let horizon=policy.horizon.max(30);
    loop{
        let rate=net_rate(actors,&members,repair,policy);
        // Even for unknown fire, budget exposure using the full horizon.
        let window=ticks_for(useful,rate).unwrap_or(horizon).clamp(30,horizon);
        let mut removed=false;
        for (a,m) in actors.iter().zip(&mut members){
            if m.fit!=Fit::Eligible{continue;}
            m.loss=loss(a,window);
            if m.loss.is_none_or(|n|n>allowed(a,policy)){
                m.fit=if m.loss.is_none(){Fit::Unknown}else{Fit::Excess};removed=true;
            }
        }
        if !removed{break;}
    }
    let rate=net_rate(actors,&members,repair,policy);
    let ticks=ticks_for(useful,rate);
    let admitted=members.iter().filter(|m|m.fit==Fit::Eligible).count();
    let unknown=actors.iter().zip(&members).any(|(a,m)|m.fit==Fit::Unknown
        ||m.fit==Fit::Eligible&&a.outgoing.unknown);
    let excess=members.iter().any(|m|m.fit==Fit::Excess);
    let distance=actors.iter().zip(&members).filter(|(_,m)|m.fit==Fit::Eligible)
        .filter_map(|(a,_)|a.entry.map(|e|e.distance)).max().unwrap_or(0);
    let value_at_risk=actors.iter().zip(&members).filter(|(_,m)|m.fit==Fit::Eligible)
        .fold(0u64,|n,(a,m)|n.saturating_add(a.replacement
            .saturating_mul(m.loss.unwrap_or(0).min(a.health))/a.health.max(1)));
    let verdict=if hp==0{Verdict::Uncertain}
        else if admitted>0&&ticks.is_some_and(|t|t<=horizon){Verdict::Favorable}
        else if excess&&admitted==0{Verdict::Overexposed}
        else if unknown{Verdict::Uncertain}
        else if admitted==0{Verdict::NoRoute}
        else if rate==0{Verdict::NoNetEffect}
        else{Verdict::TooSlow};
    Quote{verdict,members,modeled_rate:rate,repair_rate:recovery90,useful_ticks:ticks,distance,
        value_at_risk,admitted}
}

/// A homogeneous hypothetical acquisition scenario. Never count these
/// prospective bodies as assembled or currently contributing. Enemy pressure
/// is a worst-case per exposed body, not divided by research wishful thinking.
pub fn required_count(hp:u64,health:u64,fire:Fire,pressure:Fire,recovery:Option<u64>,
    policy:Policy,limit:u32)->Option<(u32,Tick)>{
    if hp==0||health==0||fire.unknown||pressure.unknown||fire.per90==0{return None;}
    let useful=hp.saturating_mul(u64::from(policy.useful_permille.clamp(1,1000))).div_ceil(1000).max(1);
    let allowed=health.saturating_mul(u64::from(policy.loss_permille.min(1000)))/1000;
    for n in 1..=limit.min(64){
        let rate=(fire.per90.saturating_mul(u64::from(n)).saturating_mul(u64::from(policy.uptime_permille.min(1000)))/1000)
            .saturating_sub(recovery.unwrap_or(0));
        let Some(t)=ticks_for(useful,rate)else{continue;};
        if t<=policy.horizon&&risk::damage(pressure,t.max(30).saturating_add(30)).is_some_and(|loss|loss<=allowed){
            return Some((n,t));
        }
    }
    None
}

/// Ranking among positively qualified candidates only. Rule replacement cost
/// and goal-specific utility are not money received. Unknown repair is not
/// a verified absence of repair; ongoing effect observations refine the quote.
pub fn opportunity(quote:&Quote,value:u64,strategic:u64)->Option<u64>{
    if quote.verdict!=Verdict::Favorable{return None;}
    let benefit=value.saturating_add(strategic).max(1);
    let time=quote.useful_ticks?.max(15).saturating_add(u64::from(quote.distance)*8);
    let friction=time.saturating_add(quote.value_at_risk/3).max(1);
    Some(benefit.saturating_mul(1024)/friction)
}

/// Evidence of positive HP deltas, not an inferred repair command. Missing
/// visibility terminates the window; duplicate same-tick samples do not add.
#[derive(Debug,Clone,Copy)]
pub struct HealthTrend{start:Tick,pub last:Tick,hp:u64,recovered:u64}
impl HealthTrend{
    pub fn new(now:Tick,hp:u64)->Self{Self{start:now,last:now,hp,recovered:0}}
    pub fn observe(&mut self,now:Tick,hp:u64){
        if now<self.last||now.saturating_sub(self.last)>45||now.saturating_sub(self.start)>360{
            *self=Self::new(now,hp);return;
        }
        if now==self.last{return;}
        self.recovered=self.recovered.saturating_add(hp.saturating_sub(self.hp));
        self.last=now;self.hp=hp;
    }
    pub fn recovery90(self,now:Tick)->Option<u64>{
        let span=self.last.saturating_sub(self.start);
        (span>=90&&now>=self.last&&now-self.last<=45)
            .then(||self.recovered.saturating_mul(90)/span)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn fire(rate:u64,volley:u64)->Fire{Fire{per90:rate,volley,unknown:false}}
    fn actor(id:u64,rate:u64,pressure:Fire)->Actor{
        Actor{id,health:500_000,replacement:900,ready:false,outgoing:fire(rate,0),
            entry:Some(Entry{pressure,approach:30,distance:5}),current:Some(Fire::default())}
    }
    fn policy()->Policy{Policy{horizon:270,useful_permille:250,loss_permille:450,uptime_permille:650}}
    #[test]
    fn many_incompatible_guns_are_not_an_observed_exposure(){
        let a=actor(1,100_000,Fire::default());
        let q=assess(&[a],500_000,None,policy());
        assert_eq!(q.verdict,Verdict::Favorable);assert!(q.eligible(1));
    }
    #[test]
    fn dangerous_barracks_surroundings_exclude_tanks_individually(){
        let a=actor(1,100_000,fire(300_000,250_000));
        let b=actor(2,100_000,Fire::default());
        let q=assess(&[a,b],500_000,None,policy());
        assert!(!q.eligible(1));assert!(q.eligible(2));
        assert_eq!(q.admitted,1);assert_eq!(q.modeled_rate,65_000);
    }
    #[test]
    fn no_effect_against_observed_recovery_and_unknown_special(){
        let a=actor(1,100_000,Fire::default());
        assert_eq!(assess(&[a],500_000,Some(70_000),policy()).verdict,Verdict::NoNetEffect);
        let a=Actor{outgoing:Fire{unknown:true,..Fire::default()},..a};
        assert_eq!(assess(&[a],500_000,None,policy()).verdict,Verdict::Uncertain);
    }
    #[test]
    fn removes_exposure_and_recalculates_effect_time(){
        let a=actor(1,100_000,fire(300_000,250_000));
        let b=actor(2,30_000,Fire::default());
        let q=assess(&[a,b],1_000_000,None,policy());
        assert_eq!(q.verdict,Verdict::TooSlow);
        assert_eq!(q.modeled_rate,19_500);
    }
    #[test]
    fn duplicate_member_and_unknown_post_are_not_extra_fire(){
        let a=actor(1,100_000,Fire::default());
        let b=Actor{id:2,entry:None,..a};
        let q=assess(&[a,a,b],500_000,None,policy());
        assert_eq!(q.admitted,1);
        assert_eq!(q.modeled_rate,65_000);
    }
    #[test]
    fn unknown_special_cannot_supply_modeled_remote_cohesion(){
        let a=actor(1,100_000,Fire::default());
        let b=Actor{id:2,outgoing:Fire{unknown:true,per90:100_000,volley:0},..a};
        let q=assess(&[a,b],500_000,None,policy());
        assert_eq!(q.admitted,1);assert!(!q.eligible(2));
        assert_eq!(q.modeled_rate,65_000);
    }
    #[test]
    fn prospective_count_is_damage_based_not_enemy_headcount(){
        let p=policy();
        let (n,_)=required_count(1_000_000,500_000,fire(30_000,0),Fire::default(),None,p,16).unwrap();
        assert_eq!(n,5);
        assert_eq!(required_count(1_000_000,500_000,fire(30_000,0),fire(10_000,300_000),None,p,16),None);
    }
    #[test]
    fn recovery_is_current_observed_delta_not_a_repair_order(){
        let mut t=HealthTrend::new(0,100_000);
        t.observe(30,90_000);t.observe(60,100_000);t.observe(90,100_000);
        assert_eq!(t.recovery90(90),Some(10_000));
        t.observe(90,200_000);assert_eq!(t.recovery90(90),Some(10_000));
        t.observe(150,100_000);assert_eq!(t.recovery90(150),None);
    }
}
