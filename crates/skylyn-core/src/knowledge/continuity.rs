//! AP052: observation handoff and protected startup are separate from
//! movement permission, spending authority, and measured wallet income.
use crate::Tick;

/// Independent mobile-control work, rather than one mandatory opening dog.
    /// Inputs describe existing work and observed contacts, not map size or
    /// guesses about hidden opponents. L1/portfolio still protects recovery.
pub fn mobile_control_need(opening:bool,frontier:bool,independent_sites:u32,infantry_contacts:u32,
    existing:u32)->u32{
    let routes=if opening{independent_sites.min(3)}else{0};
    let interception=infantry_contacts.saturating_add(2)/3;
    let work=routes.max(interception.min(3)).max(u32::from(frontier));
    existing.max(work.min(4))
}

/// Do not claim income before the first delivery. A real paid base and a
/// healthy observed native mining trip can protect a *bounded* investment
/// from the no-income deadlock guard using current cash only.
pub fn startup_hold(refinery:bool,active_trip:bool,blocked:bool,free:u64,recovery_reserve:u64)->Option<u64>{
    (refinery&&active_trip&&!blocked&&recovery_reserve>0&&free>recovery_reserve).then_some(recovery_reserve)
}

/// Broad response capability, not a named unit or hidden enemy force.
/// Relative units only; portfolio still prices build time and actual cash.
/// Existing softer or harder coverage gives the other capability more
/// marginal value, so one narrow unit need not monopolize readiness.
pub fn response_value(soft:u64,hard:u64,structure:u64,hp:u64,reach:u64,speed:u64,
    held_soft:u64,held_hard:u64)->u64{
    let weights=if held_soft>held_hard.saturating_mul(2){(1u64,4u64)}
        else if held_hard>held_soft.saturating_mul(2){(4,1)}else{(2,2)};
    soft.min(400).saturating_mul(weights.0)
        .saturating_add(hard.min(400).saturating_mul(weights.1))
        .saturating_add(structure.min(400)/2)
        .saturating_add(hp.min(1600)/4)
        .saturating_add(reach.min(20).saturating_mul(12))
        .saturating_add(speed.min(20).saturating_mul(4))
}

/// Marginal value of a missing mobile hard-target response. This is an
/// explicit field-readiness preference, not an attack order or damage
/// estimate. Do not keep buying one cheap role while the other is absent.
pub fn field_response_value(base:u64,foot:u32,mobile:u32,qualifies:bool)->u64{
    if qualifies&&foot>=2&&mobile.saturating_mul(2)<foot{
        base.saturating_add(2600).min(4000)
    }else{base}
}

/// AP098: bounded, health-weighted conventional response coverage.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Mix {
    pub soft:u64, pub hard:u64, pub count:u32, pub foot:u32, pub mobile:u32,
}
impl Mix {
    pub fn add(&mut self,soft:u64,hard:u64,health:u16,foot:bool,mobile:bool){
        if health<550||(soft==0&&hard==0){return;}
        let weight=u64::from(health.min(1000));
        self.soft=self.soft.saturating_add(soft.min(400)*weight/1000);
        self.hard=self.hard.saturating_add(hard.min(400)*weight/1000);
        self.count=self.count.saturating_add(1);
        self.foot=self.foot.saturating_add(u32::from(foot));
        self.mobile=self.mobile.saturating_add(u32::from(mobile));
    }
    /// Relative coverage against witnessed pressure, never a purchase mandate.
    pub fn bonus(self,soft:u64,hard:u64,infantry:u32,armor:u32)->u64{
        let sw=1+u64::from(infantry.min(3));
        let hw=1+u64::from(armor.min(3));
        let s=self.soft/sw; let h=self.hard/hw;
        let initial_s=if self.count==0{(sw-1)*100}else{0};
        let initial_h=if self.count==0{(hw-1)*100}else{0};
        let missing_s=h.saturating_sub(s).min(400).saturating_add(initial_s);
        let missing_h=s.saturating_sub(h).min(400).saturating_add(initial_h);
        ((soft.min(400).min(missing_s)+hard.min(400).min(missing_h))*3/2).min(600)
    }
    pub fn balance(self)->u64{self.soft.min(self.hard)}
}
#[cfg(test)]
mod mix_tests {
    use super::*;
    #[test]fn health_and_single_count(){
        let mut m=Mix::default();
        m.add(900,200,750,true,false);m.add(500,500,549,false,true);
        assert_eq!((m.soft,m.hard,m.count,m.foot,m.mobile),(300,150,1,1,0));
    }
    #[test]fn missing_role_and_pressure(){
        let mut m=Mix::default();m.add(400,0,1000,true,false);
        assert!(m.bonus(0,300,0,0)>m.bonus(300,0,0,0));
        assert!(Mix::default().bonus(0,300,0,3)>Mix::default().bonus(300,0,0,3));
        assert!(m.bonus(u64::MAX,u64::MAX,u32::MAX,u32::MAX)<=600);
    }
    #[test]fn complement(){
        let mut m=Mix::default();m.add(300,10,1000,true,false);
        let mut same=m;same.add(300,10,1000,true,false);
        m.add(10,300,1000,false,true);assert!(m.balance()>same.balance());
    }
}

/// Pick representative ranked product indices without letting a single
/// production line monopolize a bounded portfolio input. Rows are already
/// ranked by caller's task-specific utility. Busy lines remain informational
/// fallbacks only after currently available lines.
pub fn line_diverse_indices<L:Copy+Ord>(rows:&[(L,bool)],limit:usize)->Vec<usize>{
    let mut selected=Vec::new();
    let mut lines=std::collections::BTreeSet::new();
    for (i,&(line,available)) in rows.iter().enumerate(){
        if selected.len()>=limit{break;}
        if available&&lines.insert(line){selected.push(i);}
    }
    for (i,&(_,available)) in rows.iter().enumerate(){
        if selected.len()>=limit{break;}
        if available&&!selected.contains(&i){selected.push(i);}
    }
    for i in 0..rows.len(){
        if selected.len()>=limit{break;}
        if !selected.contains(&i){selected.push(i);}
    }
    selected
}

/// L3 movement of a physically assembled field cohort. The host provides
/// real arrival, distances and safety; neither a receipt nor elapsed time
/// counts as completed reconnaissance.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum PatrolStatus{Travel,Arrived,Replan}
#[derive(Debug,Clone,Copy)]
pub struct PatrolProgress{began:Tick,progress_at:Tick,best:u64}
impl PatrolProgress{
    pub fn new(now:Tick,distance:u64)->Self{Self{began:now,progress_at:now,best:distance}}
    pub fn observe(&mut self,now:Tick,members:usize,arrived:usize,distance:u64,safe:bool)->PatrolStatus{
        if members<2||!safe{return PatrolStatus::Replan;}
        if arrived>=2&&arrived>=members{return PatrolStatus::Arrived;}
        if distance<self.best{self.best=distance;self.progress_at=now;}
        if now.saturating_sub(self.progress_at)>=300||now.saturating_sub(self.began)>=1200{
            PatrolStatus::Replan
        }else{PatrolStatus::Travel}
    }
}
/// An interrupted specialist may only retry after allowing the safety
/// controller to finish its retreat. No retries are counted as progress.
pub fn retry_at(now:Tick)->Tick{now.saturating_add(180)}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn mobile_work_determines_stock_not_a_fixed_opening_count(){
        assert_eq!(mobile_control_need(true,true,3,0,0),3);
        assert_eq!(mobile_control_need(false,false,0,0,2),2);
        assert_eq!(mobile_control_need(false,false,0,0,0),0);
        assert_eq!(mobile_control_need(false,false,0,7,0),3);
    }
    #[test] fn response_value_covers_the_missing_capability(){
        let anti_soft=response_value(100,20,25,200,5,5,300,10);
        let anti_hard=response_value(20,100,25,200,5,5,300,10);
        assert!(anti_hard>anti_soft);
        assert!(response_value(100,20,25,200,5,5,10,300)>response_value(20,100,25,200,5,5,10,300));
    }
    #[test] fn missing_mobile_coverage_has_bounded_marginal_value(){
        assert_eq!(field_response_value(600,4,0,true),3200);
        assert_eq!(field_response_value(600,4,2,true),600);
        assert_eq!(field_response_value(600,4,0,false),600);
        assert_eq!(field_response_value(2000,4,0,true),4000);
    }
    #[test] fn patrol_is_a_recurrent_coherent_observed_leg(){
        let mut p=PatrolProgress::new(0,30);
        assert_eq!(p.observe(20,2,0,28,true),PatrolStatus::Travel);
        assert_eq!(p.observe(40,2,1,10,true),PatrolStatus::Travel);
        assert_eq!(p.observe(60,2,2,0,true),PatrolStatus::Arrived);
        let mut p=PatrolProgress::new(0,20);
        assert_eq!(p.observe(100,1,1,0,true),PatrolStatus::Replan);
        assert_eq!(p.observe(100,2,0,20,false),PatrolStatus::Replan);
        assert_eq!(p.observe(300,2,0,20,true),PatrolStatus::Replan);
    }
    #[test] fn startup_hold_requires_physical_progress_and_cash(){
        assert_eq!(startup_hold(true,true,false,6900,2000),Some(2000));
        assert_eq!(startup_hold(true,true,false,2000,2000),None);
        assert_eq!(startup_hold(true,false,false,6900,2000),None);
        assert_eq!(startup_hold(true,true,true,6900,2000),None);
        assert_eq!(startup_hold(false,true,false,6900,2000),None);
        assert_eq!(retry_at(100),280);
    }
}

#[cfg(test)]
mod ap080_tests{
    use super::*;
    #[test]
    fn shortlist_retains_available_lines_before_cheaper_busy_rows(){
        let rows=[(0,false),(0,false),(1,true),(1,true),(2,true),(2,true)];
        assert_eq!(line_diverse_indices(&rows,3),vec![2,4,3]);
        assert_eq!(line_diverse_indices(&rows,0),Vec::<usize>::new());
        assert_eq!(line_diverse_indices(&rows[..2],4),vec![0,1]);
    }
}
