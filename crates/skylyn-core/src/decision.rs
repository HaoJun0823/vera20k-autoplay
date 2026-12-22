//! AP031 L1: select demand-relative objectives, publish/revise their AP029
//! mandates, and explicitly limit product substitutions and purchase tranches.
//! No host objects, jobs, native commands, queue, stock or wallet owner.
use std::collections::{BTreeMap,BTreeSet};
use crate::{ActorId,Tick,contracts::{DecisionRef,DemandRef},
    demand::{DecisionCause,Error,Mandates,Purpose,PurchaseAllowance,Requirement},
    knowledge::economy::MoneyRange};

#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Capability {
    YardMaker,PowerPlant,Refinery,Harvester,InfantryFactory,VehicleFactory,
    Screen,AntiAir,Scout,Engineer,LineCombat,Siege,Raider,Naval,Technology,Occupier,Escort,CombatSupport,Transport,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Area { Home,Delivery,Target(ActorId),Field,Support{target:ActorId,step:u64},Infrastructure{capability:Capability,step:u64} }
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub struct NeedKey { pub capability:Capability,pub area:Area }

/// Stable logical goal identities, independent of revision or chosen product.
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Goal {
    Foundation(Capability),Defense,AirDefense,Reserve,Survey,
    Capture(ActorId),Contest(ActorId),SurveyAsset(ActorId),Intercept(ActorId),Raid(ActorId),Breach(ActorId),Attack(ActorId),
    /// Recurring field control: independent safe legs for actual stock.
    /// Purchasing and exact remote attacks stay separate.
    Muster,Rebuild,Expansion,Technology{target:ActorId,step:u64},
    Infrastructure{capability:Capability,step:u64},
    EngineerStandby,BridgeRepair(ActorId),MobileStandby,Garrison(ActorId),ScreenBreach(ActorId),ProtectIncome(ActorId),SupportFront(ActorId),FerryPassenger(ActorId),FerryCarrier(ActorId),
}
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct Scope { pub production:bool,pub forces:bool,pub abilities:bool }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Need {
    pub goal:Goal,pub key:NeedKey,pub purpose:Purpose,pub threshold:u32,
    /// Maximum new approvals in one explicit L1 review, not total army size.
    pub max_new:u32,pub priority:u16,pub window:Option<Tick>,
    pub requires_forces:bool,
}
const FORECAST_GROUND_PRIORITY:u16=113;
const FORECAST_AIR_PRIORITY:u16=115;
impl Need {
    /// Readiness must not recall an active income/support/survey duty as
    /// though an inferred attacker were a confirmed home emergency.
    pub fn forecast_readiness(self)->bool{
        matches!((self.goal,self.priority),(Goal::Defense,FORECAST_GROUND_PRIORITY)|(Goal::AirDefense,FORECAST_AIR_PRIORITY))
    }
    /// Procurement policy is a quote for this review, not the identity
    /// of the existing force/stock duty. All other fields stay exact.
    fn same_duty(self, other:Self)->bool {
        Self{max_new:other.max_new,..self}==other
    }
    fn permitted(self,s:Scope)->bool {
        (s.production||s.forces)&&(!self.requires_forces||s.forces)
    }
}

/// L0/host candidate qualification. Only Ready alternatives can grant a
/// purchase. Missing prerequisites require review, not an automatic build.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Readiness { Ready,Prerequisites,Unavailable,Unknown }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Product<K> {
    pub key:K,pub price:u64,pub base_ticks:Option<Tick>,
    /// Demand-relative quality, not global unit strength.
    pub suitability:u64,pub readiness:Readiness,
}
#[derive(Debug,Clone)]
pub struct Proposal<K> {
    pub need:Need,
    /// Coarse L1 inventory evidence, NOT L2 allocated or delivered supply.
    pub stock_hint:u32,
    /// Candidate set for this exact goal. Never treated as native admission.
    pub products:Vec<Product<K>>,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum AssetKind { Income,ImmediateCapability,NeededService,ReserveService,Recovery }
#[derive(Debug,Clone,Copy)]
pub struct Asset {
    pub target:ActorId,pub kind:AssetKind,
    /// Own conditional net receipts minus estimated investment; never wallet.
    pub own_net:Option<MoneyRange>,
    /// Independently estimated prevention of rival receipts, if supported.
    pub denial:Option<MoneyRange>,
    pub distance:u32,pub entry_candidate:bool,pub risk_known_acceptable:bool,
    /// Current hostile pressure, not merely absence of route evidence.
    pub contestable:bool,
    /// L0 witnessed present qualified cohort for a bounded control task.
    /// No recalled memory or prospective purchase is included.
    pub control_stock:u32,
    /// Previously observed, currently out of sight. This licenses a bounded
    /// investigation/approach, never a new hidden native Capture or spending.
    pub remembered:bool,
    /// Static map conditional opportunity, not a current observation.
    pub authored:bool,
}
impl Asset {
    pub fn rank(self,recovery:bool)->Option<(u8,u8,i64,std::cmp::Reverse<u32>,std::cmp::Reverse<ActorId>)> {
        // An unreachable authored site is still known geography, but it
        // cannot justify a ground engineer or an exact survey purchase.
        if self.authored&&!self.entry_candidate{return None;}
        let relative=self.own_net.and_then(|own| {
            self.denial.map_or(Some(own),|denied|own.checked_add(denied))
        });
        let gain=relative.map_or(0,|r|r.low());
        // Treat a plausible rival startup as an urgency preference, not
        // certain denial, expected value, or extra wallet credits.
        let urgency=self.denial.map_or(0,|r|r.high().saturating_sub(r.low()).max(0)/2);
        let preference=gain.saturating_add(urgency);
        // A real cash advantage precedes a service with no immediate use.
        // A recovery asset can outrank it when a prerequisite chain failed.
        let class=match self.kind {
            AssetKind::Recovery if recovery=>4,
            AssetKind::Income if relative.is_some_and(|r|r.low()>0)=>3,
            AssetKind::ImmediateCapability=>2,
            AssetKind::NeededService=>1,
            AssetKind::ReserveService if !recovery=>0,
            _=>return None,
        };
        let method=if self.entry_candidate&&self.risk_known_acceptable{3}
            else if self.contestable&&self.control_stock>0{2}
            else if self.remembered{1}else{0};
        Some((class,method,crate::knowledge::economic_advantage::capture_density(preference,self.distance),
            std::cmp::Reverse(self.distance),std::cmp::Reverse(self.target)))
    }
}

/// AP109: one incremental ordinary combat product. A paid product still
/// being delivered may keep this gap stock-only, never authorize a second.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct CapacityMuster { pub threshold:u32,pub purchase:bool }

#[derive(Debug,Clone,Copy,Default)]
pub struct Facts {
    pub scope:Scope,pub field_only:bool,pub opening:bool,pub emergency:bool,
    pub recovery:bool,pub alternate_income:bool,pub yard:bool,pub yard_maker:bool,
    pub power_short:bool,pub power_plants:u32,pub refineries:u32,pub active_miners:u32,
    pub mining_capacity:Option<u32>,pub refinery_capacity:Option<u32>,
    pub mining_stalled:bool,pub income_strained:bool,pub refinery_pressure:bool,
    /// Positive spare-capacity witness for optional worker purchases;
    /// physical stock/unknown diagnosis alone cannot authorize growth.
    pub miner_growth_ready:bool,
    pub observed_opponents:u32,
    pub infantry_factory:bool,pub vehicle_factory:bool,
    pub home_raiders:u32,pub air_threats:u32,pub economy_stable:bool,
    /// AP103 bounded readiness, separate from actual home contact/emergency.
    pub forecast_air:u32,pub forecast_ground:u32,
    pub survey_needed:bool,pub expand:bool,pub rebuild_force:bool,
    /// AP118 native expansion quote: downstream cost, time, ordinary
    /// response price, present free capital (not forecast income).
    pub expansion_followup:Option<(u64,u64,u64,u64)>,
    pub expansion_bay:bool,
    /// A real secondary berth with no incoming or local compatible worker.
    pub expansion_worker:bool,
    pub existing_engineers:u32,pub existing_scouts:u32,pub mobile_control:u32,pub bridge_target:Option<ActorId>,
    pub existing_line:u32,pub existing_support:u32,pub garrison:Option<(ActorId,u32)>,
    /// A native producer and a real missing-seat investment, not generic
    /// permission to buy just because the economy is working.
    pub garrison_purchase:bool,
    pub preferred_asset:Option<ActorId>,
    pub committed_capture:Option<(ActorId,u32)>,pub committed_contest:Option<(ActorId,u32)>,
    pub offensive_target:Option<ActorId>,pub offensive_size:u32,
    /// AP046: only a current feasible acquisition quote can buy new
    /// front stock. Existing or committed stock gives a stock-only duty.
    pub offensive_preparation:bool,pub offensive_window:Option<Tick>,
    /// A positive, bounded L1 readiness purchase when no exact front exists.
    pub readiness_size:Option<u32>,
    /// Independent, measured spare ground-production capacity. Host binding
    /// and the exact portfolio remain mandatory; not an ongoing army quota.
    pub capacity_muster:Option<CapacityMuster>,
    pub breach_target:Option<ActorId>,pub raid_target:Option<ActorId>,pub intercept_target:Option<ActorId>,
    pub protect_income:Option<(ActorId,u32)>,pub raid_stock_only:bool,
    pub ferry_target:Option<ActorId>,
    pub regional_survey:Option<ActorId>,
}
impl Facts{
    pub fn forecast_only(&self,goal:Goal)->bool{
        !self.emergency&&match goal{
            Goal::AirDefense=>self.forecast_air>0&&self.air_threats==0,
            Goal::Defense=>self.forecast_ground>0&&self.home_raiders==0,
            _=>false,
        }
    }
}
fn need(goal:Goal,capability:Capability,area:Area,purpose:Purpose,threshold:u32,
        max_new:u32,priority:u16,window:Option<Tick>,requires_forces:bool)->Need {
    Need{goal,key:NeedKey{capability,area},purpose,threshold,max_new,priority,window,requires_forces}
}
fn foundation(c:Capability,threshold:u32,priority:u16)->Need {
    need(Goal::Foundation(c),c,Area::Home,Purpose::Economy,threshold,threshold.min(2),priority,None,false)
}

/// Demand thresholds rather than a perpetual production loop. Recovery and
/// actual home threats preempt optional capital/force commitments. A missing
/// ore survey is not an order for unlimited harvesters. Phases and capacities
/// are policy inputs from the host, not wall-clock or named stock rules.
pub fn choose(f:Facts,assets:&[Asset])->Vec<Need> {
    choose_with_commitments(f,assets,&[])
}
/// Every paid/allocated exact asset project remains independent. The host
/// supplies only current commitments; this is not hidden site discovery.
pub fn choose_with_commitments(f:Facts,assets:&[Asset],commitments:&[(ActorId,u32)])->Vec<Need> {
    use Capability as C;
    let mut goals=Vec::new();
    if f.scope.production&&!f.field_only {
        if !f.yard {
            goals.push(need(Goal::Foundation(C::YardMaker),C::YardMaker,Area::Home,
                Purpose::Recovery,1,1,120,None,false));
        } else {
            if f.power_short {
                let mut p=foundation(C::PowerPlant,f.power_plants.saturating_add(1),108);
                p.max_new=1;goals.push(p);
            }
            // These are candidate capability gaps, NOT an ordered build script.
            // Native L0 quotes feasibility and the L1 portfolio compares full
            // acquisition sequences before any new allowance is published.
            if !f.infantry_factory {goals.push(foundation(C::InfantryFactory,1,108));}
            if !f.vehicle_factory {goals.push(foundation(C::VehicleFactory,1,108));}
            if !f.alternate_income {
                let expand_bays=f.refineries>0&&f.economy_stable&&!f.emergency&&!f.recovery
                    &&(f.expansion_bay||f.refinery_pressure&&!f.mining_stalled&&f.active_miners>=2
                    &&f.refinery_capacity.is_some_and(|n|n>f.refineries));
                let bays=f.refineries.max(1).saturating_add(u32::from(expand_bays));
                let mut bay=foundation(C::Refinery,bays,108);bay.max_new=u32::from(f.refineries==0||expand_bays);
                goals.push(bay);
                if f.refineries>0 {
                    let extra=f.economy_stable&&!f.emergency&&!f.recovery
                        &&(f.expansion_worker||!f.mining_stalled&&f.miner_growth_ready
                            &&!f.refinery_pressure&&f.mining_capacity.is_some_and(|n|n>f.active_miners));
                    let desired=f.active_miners.max(1).saturating_add(u32::from(extra&&f.active_miners>0));
                    let mut work=foundation(C::Harvester,desired,108);
                    work.max_new=u32::from(f.active_miners==0||extra);
                    goals.push(work);
                }
            }
        }
    } else if f.scope.forces&&!f.field_only&&f.refineries>0 {
        // Existing workers can remain a coherent economic duty with
        // production disabled; no purchase allowance can be issued.
        goals.push(foundation(C::Harvester,1,114));
    }
    if f.scope.forces||f.scope.production {
        let area=if f.scope.forces{Area::Home}else{Area::Delivery};
        let actual=f.emergency||f.home_raiders>0;
        let ground=f.home_raiders.saturating_sub(f.air_threats);
        if actual&&(ground>0||f.air_threats==0) {
            let n=if ground<=2{4}else if ground<=5{6}else{(ground.saturating_add(3)/2*2).clamp(8,16)};
            goals.push(need(Goal::Defense,C::Screen,area,Purpose::Defense,n,n.min(3),119,None,f.scope.forces));
        }else if !actual&&f.forecast_ground>0&&f.economy_stable&&!f.recovery&&!f.field_only{
            // A small preparedness duty; no fictitious emergency or raid.
            goals.push(need(Goal::Defense,C::Screen,area,Purpose::Defense,f.forecast_ground.min(2),1,FORECAST_GROUND_PRIORITY,None,f.scope.forces));
        }
        let aa=f.air_threats.max(f.forecast_air).min(4);
        if aa>0{
            let actual_air=f.air_threats>0;
            goals.push(need(Goal::AirDefense,C::AntiAir,area,Purpose::Defense,aa,
                if actual_air{aa.min(2)}else{u32::from(!f.emergency)},if actual_air{117}else{FORECAST_AIR_PRIORITY},None,f.scope.forces));
        }
    }
    // Protection uses verified existing stock, never an automatic new army.
    // Emergency home defence remains higher priority.
    if f.scope.forces&&!f.emergency {
        if let Some((site,n))=f.protect_income.filter(|(_,n)|*n>0){
            goals.push(protect_income_need(site,n));
        }
    }
    if !f.emergency && f.scope.forces {
        if let Some(target)=f.intercept_target {
            // Existing qualified scout/fighter only. Do not order new troops
            // for a fleeting engineer whose capture window may already close.
            goals.push(need(Goal::Intercept(target),C::Raider,Area::Target(target),
                Purpose::Defense,1,0,115,Some(450),true));
        }
        if let Some(target)=f.ferry_target{
            goals.push(need(Goal::FerryPassenger(target),C::Engineer,Area::Target(target),
                Purpose::AssetControl,1,0,116,None,true));
            goals.push(need(Goal::FerryCarrier(target),C::Transport,Area::Target(target),
                Purpose::AssetControl,1,0,116,None,true));
        }
        let regional=f.regional_survey.filter(|_|!f.recovery&&f.existing_scouts>0);
        if let Some(target)=regional{
            // A specific observed-capable existing scout, not a purchase
            // or an order to traverse an inaccessible island perimeter.
            goals.push(need(Goal::SurveyAsset(target),C::Scout,Area::Target(target),
                Purpose::AssetControl,1,0,114,Some(600),true));
        }
        let opening_scout=f.opening&&f.yard&&f.survey_needed;
        let reserved=u32::from(regional.is_some());
        let scouts=f.mobile_control.max(f.existing_scouts).max(u32::from(f.survey_needed)).min(4).saturating_sub(reserved);
        if scouts>0{
            // Each purchased scout corresponds to outstanding field work.
            // Existing dogs retain bounded work after the last reveal.
            goals.push(need(Goal::Survey,C::Scout,Area::Field,Purpose::ImmediateTask,
                scouts,u32::from(f.scope.production&&scouts>f.existing_scouts.saturating_sub(reserved)),
                if opening_scout{113}else{81},None,true));
        }
        // Select the best control/survey project. Additional profitable
        // paths below compete for independent exact engineer allocations.
        let best=assets.iter().copied().filter(|a|a.kind!=AssetKind::ReserveService||f.existing_engineers>0&&a.entry_candidate&&a.risk_known_acceptable).filter_map(|a|a.rank(f.recovery).map(|r|(r,a)))
            .max_by_key(|(r,_)|*r);
        let preferred=assets.iter().copied().find(|a|Some(a.target)==f.preferred_asset&&(a.kind!=AssetKind::ReserveService||f.existing_engineers>0&&a.entry_candidate&&a.risk_known_acceptable))
            .and_then(|a|a.rank(f.recovery).map(|r|(r,a)));
        // Keep paid or physically assigned exact capture while its latest
        // evidence is not disproved. Loss of sight is not evidence of loss.
        let committed=f.committed_capture.and_then(|(id,_)|assets.iter().copied()
            .find(|a|a.target==id)
            .filter(|a|a.rank(f.recovery).is_some()));
        // A live allocated control operation is not a new promise. Preserve
        // the exact site through transient fire/risk changes until L3 reports
        // a failure, or observed safe entry supersedes the control duty.
        let committed_control=f.committed_contest.filter(|(_,n)|*n>0).and_then(|(id,_)|assets.iter().copied()
            .find(|a|a.target==id&&!a.remembered&&a.contestable&&a.rank(f.recovery).is_some()));
        let selected=committed.or(committed_control).or_else(||match (best,preferred) {
            (Some((best_rank,best)),Some((old_rank,old))) if best_rank.0==old_rank.0&&best_rank.1==old_rank.1
                &&best_rank.2.saturating_sub(old_rank.2)<500
                &&best_rank.2<=old_rank.2.saturating_add(old_rank.2.max(0)/2).saturating_add(100)
                &&old.distance<=best.distance.saturating_add(8)=>Some(old),
            (best,_)=>best.map(|(_,a)|a),
        });
        if let Some(asset)=selected {
            if asset.entry_candidate&&asset.risk_known_acceptable||committed.is_some()
                ||asset.remembered&&f.existing_engineers>0{
                let max_new=f.committed_capture.filter(|(id,_)|*id==asset.target)
                    .map_or(u32::from(!asset.remembered&&asset.kind!=AssetKind::ReserveService),|(_,max_new)|max_new);
                goals.push(need(Goal::Capture(asset.target),C::Engineer,Area::Target(asset.target),
                    Purpose::AssetControl,1,max_new,112,Some(1800),true));
            }else if asset.kind!=AssetKind::ReserveService&&asset.contestable&&!asset.remembered&&(asset.control_stock>0
                ||committed_control.is_some_and(|a|a.target==asset.target)){
                // Use currently qualified stock or retain actual duty; no
                // fixed three-unit purchase or doomed engineer.
                let cohort=f.committed_contest.filter(|(id,n)|*id==asset.target&&*n>0)
                    .map_or(asset.control_stock,|(_,n)|n);
                goals.push(need(Goal::Contest(asset.target),C::Screen,Area::Target(asset.target),
                    Purpose::AssetControl,cohort.min(4),0,111,Some(1800),true));
            }else if asset.kind!=AssetKind::ReserveService&&(asset.remembered||f.existing_scouts==0)
                &&regional!=Some(asset.target){
                // Already-visible unsafe sites do not consume the only
                // general surveyor indefinitely. L0 keeps their evidence;
                // the existing survey/field cohort can seek alternatives.
                goals.push(need(Goal::SurveyAsset(asset.target),C::Scout,Area::Target(asset.target),
                    Purpose::AssetControl,1,u32::from(f.existing_scouts==0),if opening_scout{114}else{96},Some(1200),true));
            }
        }
        // Preserve every live exact commitment, including a previously
        // observed site in fog. No new purchase for a remembered target.
        for &(target,max_new) in commitments{
            if goals.iter().any(|n|n.goal==Goal::Capture(target)){continue;}
            if assets.iter().any(|a|a.target==target&&a.rank(f.recovery).is_some()){
                goals.push(need(Goal::Capture(target),C::Engineer,Area::Target(target),
                    Purpose::AssetControl,1,max_new,112,Some(1800),true));
            }
        }
        // Independent positive-return capture projects compete for the
        // same protected budget/infantry line. A four-well map is not a
        // one-engineer script; neither is it a quota of four engineers.
        let mut alternatives:Vec<_>=assets.iter().copied()
            .filter(|a|selected.is_none_or(|first|first.target!=a.target)
                &&a.entry_candidate&&a.risk_known_acceptable&&!a.remembered)
            .filter_map(|a|a.rank(f.recovery).map(|rank|(rank,a))).collect();
        alternatives.sort_by_key(|(rank,_)|std::cmp::Reverse(*rank));
        for (_,a) in alternatives{
            let used=goals.iter().filter(|n|matches!(n.goal,Goal::Capture(_))).count() as u32;
            if used>=4||goals.iter().any(|n|n.goal==Goal::Capture(a.target)){continue;}
            let paying=used>=f.existing_engineers&&f.scope.production&&!f.field_only
                &&!f.recovery&&a.kind==AssetKind::Income;
            if !paying&&used>=f.existing_engineers{continue;}
            goals.push(need(Goal::Capture(a.target),C::Engineer,Area::Target(a.target),
                Purpose::AssetControl,1,u32::from(paying),112,Some(1800),true));
        }
        // Use existing qualified raiders even before the first stable
        // income loop; only paid expansion of the raid needs spare economy.
        if let Some(target)=f.raid_target.filter(|_|f.raid_stock_only
            ||f.economy_stable&&!f.recovery&&!f.field_only){
            goals.push(need(Goal::Raid(target),C::Raider,Area::Target(target),
                Purpose::AssetControl,1,u32::from(!f.raid_stock_only),
                if f.raid_stock_only{101}else{88},Some(1200),true));
        }
        if f.rebuild_force&&f.economy_stable {
            let n=f.offensive_size.clamp(4,12);
            goals.push(need(Goal::Rebuild,C::LineCombat,Area::Delivery,
                Purpose::Recovery,n,3,102,None,false));
        }
        // A witnessed favorable force is not a purchase request. Existing
        // physical stock can exploit a window even without a mature ore
        // economy; host evidence excludes unsafe/recovery commitments.
        let stock_front=f.offensive_target.filter(|_|!f.offensive_preparation);
        if let Some(target)=stock_front{
            goals.push(need(Goal::Attack(target),C::LineCombat,Area::Target(target),
                Purpose::ImmediateTask,f.offensive_size.clamp(1,16),0,90,
                f.offensive_window.or(Some(2700)),true));
        }
        if stock_front.is_none()&&f.breach_target.is_none()&&f.existing_line>0
            &&(!f.economy_stable||f.field_only||f.recovery)&&(!f.recovery||f.field_only){
            goals.push(need(Goal::Muster,C::LineCombat,Area::Field,
                Purpose::ImmediateTask,f.existing_line,0,87,None,true));
        }
        if f.economy_stable&&!f.recovery&&!f.field_only {
            // Above the ordinary readiness cap only one new physical unit
            // may be requested from the explicit incremental investment.
            let capacity=f.capacity_muster.filter(|p|f.scope.production&&f.scope.forces
                &&f.existing_line.checked_add(1)==Some(p.threshold));
            let readiness=capacity.or_else(||f.readiness_size.map(|n|CapacityMuster{
                threshold:n.min(16),purchase:true}));
            if stock_front.is_none(){
                if let Some(target)=f.breach_target {
                    // A bounded initial standoff tranche. Protection is
                    // independently justified by observed exposure, never a
                    // fixed screen quota or prerequisite for safe firing.
                    goals.push(need(Goal::Breach(target),C::Siege,Area::Target(target),
                        Purpose::ImmediateTask,1,u32::from(f.scope.production),95,Some(2700),true));
                }else if let Some(target)=f.offensive_target {
                    let n=f.offensive_size.clamp(1,16);
                    goals.push(need(Goal::Attack(target),C::LineCombat,Area::Target(target),
                        Purpose::ImmediateTask,n,u32::from(f.scope.production&&f.offensive_preparation),
                        90,f.offensive_window.or(Some(2700)),true));
                }else if f.existing_line>0||readiness.is_some(){
                    // Existing stock may muster. Only a measured positive
                    // readiness gap licenses a new first-step quote.
                    let n=readiness.map_or(0,|p|p.threshold);
                    let threshold=n.max(f.existing_line).max(1);
                    goals.push(need(Goal::Muster,C::LineCombat,Area::Field,
                        Purpose::ImmediateTask,threshold,u32::from(f.scope.production
                            &&n>f.existing_line&&readiness.is_some_and(|p|p.purchase)),
                        87,None,true));
                }
            }
            // A stock-only offensive or siege does not by itself meet the
            // separately measured field-readiness requirement. L1 may
            // authorize one incremental acquisition from uncommitted stock;
            // the native portfolio still compares it against defense,
            // income recovery and exact siege investment.
            if (stock_front.is_some()||f.breach_target.is_some()||f.offensive_preparation&&f.offensive_target.is_some())
                &&let Some(p)=readiness.filter(|p|p.threshold>f.existing_line){
                goals.push(need(Goal::Muster,C::LineCombat,Area::Field,
                    Purpose::ImmediateTask,p.threshold,u32::from(f.scope.production&&p.purchase),87,None,true));
            }
            // A second base is a competing project, not an obligation once
            // a viable stock opportunity is observed. The portfolio still
            // compares the full expansion cost/time alongside a live front.
            if f.expand&&f.scope.production {
                goals.push(need(Goal::Expansion,C::YardMaker,Area::Field,
                    Purpose::Economy,1,u32::from(!f.yard_maker),85,Some(7200),true));
            }
        }
        // An exact front or siege does not consume unrelated physical stock.
        // This is stock-only authority, independent of the AP069 purchase
        // tranche; emergency and income recovery retain their old priorities.
        if !f.recovery&&f.existing_line>0&&!goals.iter().any(|n|n.goal==Goal::Muster){
            goals.push(need(Goal::Muster,C::LineCombat,Area::Field,
                Purpose::ImmediateTask,f.existing_line,0,87,None,true));
        }
    }
    if f.scope.forces&&f.existing_engineers>0 {
        if !f.emergency {
            if let Some(id)=f.bridge_target{
                goals.push(need(Goal::BridgeRepair(id),C::Engineer,Area::Target(id),
                    Purpose::ImmediateTask,1,0,79,Some(1800),true));
            }
        }
        // Lower priority than every exact capture. This is a stock-only
        // safe staging/availability duty, never permission to build more.
        goals.push(need(Goal::EngineerStandby,C::Engineer,Area::Home,
            Purpose::Recovery,8,0,40,None,true));
    }
    if f.scope.forces {
        // Explicit L1 stock-only mobile staging/recall authority; a surplus
        // fighter is not an excuse to produce another one.
        if f.existing_line>0||f.existing_support>0 {
            goals.push(need(Goal::MobileStandby,C::CombatSupport,Area::Field,
                Purpose::Recovery,crate::knowledge::activation::standby_capacity(f.existing_line,f.existing_support),0,30,None,true));
        }
        if !f.emergency&&!f.recovery {
            if let Some((site,count))=f.garrison.filter(|(_,n)|*n>0){
                goals.push(need(Goal::Garrison(site),C::Occupier,Area::Target(site),
                    Purpose::ImmediateTask,count,u32::from(f.scope.production&&f.economy_stable&&f.garrison_purchase),
                    88,Some(1800),true));
            }
        }
    }
    // A distinct strategic reserve is a positive L1 decision, not L2's
    // habit of filling an idle factory. It can support a production-only
    // player, but never authorize movement of that player's army.
    if f.scope.production&&!f.scope.forces&&!f.emergency&&!f.recovery&&!f.rebuild_force&&f.economy_stable
        &&(f.infantry_factory||f.vehicle_factory)
        &&f.breach_target.is_none()&&f.offensive_target.is_none() {
        if let Some(n)=f.readiness_size.filter(|&n|n>f.existing_line){
            goals.push(need(Goal::Reserve,C::LineCombat,Area::Delivery,
                Purpose::StrategicReserve,n.clamp(1,8),1,72,None,false));
        }
    }
    goals.retain(|n|n.permitted(f.scope));
    goals.sort_by_key(|n|(std::cmp::Reverse(n.priority),n.goal));
    goals
}

/// One explicitly approved support step for an existing breach objective.
/// Host proved only that the immediate step is feasible; L2 must still
/// validate its actual producer/site. No automatic prerequisite expansion.
pub fn technology_step(parent:Need,step:u64)->Option<Need>{
    let Goal::Breach(target)=parent.goal else{return None;};
    Some(need(Goal::Technology{target,step},Capability::Technology,Area::Support{target,step},
        Purpose::ImmediateTask,1,1,parent.priority.saturating_add(1),parent.window,true))
}

/// An explicit L1 support step for a blocked critical foundation. It
/// is a distinct requirement, not authority for L2 to recursively buy tech.
pub fn infrastructure_step(parent:Need,step:u64)->Option<Need>{
    let capability=match parent.goal{Goal::Foundation(c)=>c,
        Goal::Capture(_)|Goal::SurveyAsset(_)|Goal::Survey|Goal::Defense|Goal::AirDefense|Goal::Expansion=>parent.key.capability,
        _=>return None};
    Some(need(Goal::Infrastructure{capability,step},Capability::Technology,
        Area::Infrastructure{capability,step},Purpose::Economy,1,1,
        parent.priority.saturating_add(1),None,false))
}

/// A stock-only exact protection duty. Native L1 may publish several
/// independently witnessed sites after joint actor/contact allocation.
/// AP120: a stock-only alternative, not a new engineer purchasing policy.
/// The host supplies current/preliminary qualified route evidence.
pub fn capture_stock_need(site:ActorId)->Need{
    need(Goal::Capture(site),Capability::Engineer,Area::Target(site),
        Purpose::AssetControl,1,0,112,Some(1800),true)
}
pub fn protect_income_need(site:ActorId,n:u32)->Need{
    need(Goal::ProtectIncome(site),Capability::Screen,Area::Target(site),
        Purpose::Defense,n.min(3),0,116,None,true)
}

/// Existing specialized stock can support an ordinary front in parallel.
/// This exact objective never opens a purchase tranche.
pub fn stock_breach_need(target:ActorId,n:u32)->Option<Need>{
    (n>0).then(||need(Goal::Breach(target),Capability::Siege,Area::Target(target),
        Purpose::ImmediateTask,n.min(3),0,95,Some(2700),true))
}

/// Recall flexible standing stock, not a second strategic decision. The
/// native host independently proves actor compatibility and interruptibility.
/// An active exact assault, raid, capture or garrison cannot be stolen.
pub fn recall_allowed(from:Need,to:Need)->bool{
    if from.priority>=to.priority||from.goal==to.goal{return false;}
    if to.forecast_readiness(){return matches!(from.goal,Goal::MobileStandby|Goal::Reserve|Goal::Muster);}
    match from.goal{
        Goal::EngineerStandby=>matches!(to.goal,Goal::Capture(_)|Goal::BridgeRepair(_)|Goal::FerryPassenger(_)),
        Goal::Survey=>matches!(to.goal,Goal::Intercept(_)|Goal::SurveyAsset(_)|Goal::SupportFront(_)|Goal::Defense),
        Goal::MobileStandby|Goal::Reserve=>matches!(to.goal,Goal::Defense|Goal::AirDefense|
            Goal::Attack(_)|Goal::Breach(_)|Goal::Contest(_)|Goal::Muster|Goal::Rebuild|
            Goal::Garrison(_)|Goal::Raid(_)|Goal::Intercept(_)|Goal::ScreenBreach(_)|Goal::SupportFront(_)|Goal::ProtectIncome(_)|Goal::FerryCarrier(_)),
        Goal::Muster|Goal::Rebuild=>matches!(to.goal,Goal::Garrison(_)|Goal::Defense|Goal::AirDefense|Goal::Contest(_)|Goal::Breach(_)|Goal::ScreenBreach(_)|Goal::SupportFront(_)|Goal::ProtectIncome(_)|Goal::Raid(_)|Goal::Intercept(_)|Goal::Attack(_)),
        Goal::ProtectIncome(_)|Goal::SupportFront(_)=>matches!(to.goal,Goal::Defense|Goal::AirDefense),
        _=>false,
    }
}

/// Exact authorized substitute and its per-product price ceiling.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Substitute<K> { pub product:K,pub max_price:u64 }
#[derive(Debug,Clone)]
pub struct Record<K> {
    pub need:Need,pub decision:Option<DecisionRef>,pub deadline:Option<Tick>,
    /// Published revision ceiling, retained across procurement suspension.
    /// For current spending rights consult Mandates::requirement / allows_product.
    pub allowance:Option<PurchaseAllowance>,pub substitutes:Vec<Substitute<K>>,
    pub stock_hint:u32,
    /// Latest L0 candidates are informational; only substitutes grant authority.
    pub candidates:Vec<Product<K>>,
    /// If a live decision once granted purchases, silence or completion does
    /// not renew them. A new explicit review/cause is required.
    granted:bool,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Change {
    pub goal:Goal,pub previous:Option<DecisionRef>,pub current:Option<DecisionRef>,
    pub cause:DecisionCause,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReviewReason { AllowanceExhausted,Blocked,Deadline,ResourceConflict }
#[derive(Debug,Clone,Copy)]
pub struct Review {
    pub expected:DecisionRef,pub reason:ReviewReason,
    pub actual_gap:u32,pub pending:u32,pub unallocated:u32,
}

/// Complete, post-allocation L2 evidence, never purchase authority. The
/// reference and need key are part of the observation: an old actor count
/// must not be replayed against a changed target or threshold.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct SupplyReport {
    pub demand:DemandRef,pub key:NeedKey,pub observed_at:Tick,
    pub progress:crate::demand::Progress,pub external:u32,
}
impl SupplyReport {
    pub fn current(self,now:Tick,demand:DemandRef,need:Need)->bool {
        self.demand==demand&&self.key==need.key&&self.progress.threshold==need.threshold
            &&now>=self.observed_at&&now-self.observed_at<=120
    }
    pub fn covered(self)->u32 {
        self.progress.usable.saturating_add(self.progress.pending)
            .saturating_add(self.external).saturating_add(self.progress.unallocated)
            .min(self.progress.threshold)
    }
    pub fn uncovered(self)->u32 {self.progress.threshold.saturating_sub(self.covered())}
    // Wait for actual native output/recall before replenishing an exhausted
    // tranche. A paid unit is not an excuse to restart another authorization.
    pub fn can_replenish(self)->bool {
        self.uncovered()>0&&self.progress.pending==0&&self.progress.unallocated==0
    }
}

/// The L1 owner only. Runtime has one of these per strategy/director epoch.
/// L2 receives &Mandates plus exact product permission; it cannot revise.
#[derive(Debug)]
pub struct Council<K> {
    scope:Scope,mandates:Mandates<NeedKey>,records:BTreeMap<Goal,Record<K>>,
    // Expired logical goals remain blocked until changed evidence or the
    // explicit review path. Store their last revision for review binding.
    expired:BTreeMap<Goal,DecisionRef>,
    // None is the legacy non-portfolio API. Some is a current explicit
    // L1 first-step choice, separate from persistent policy/stock duties.
    portfolio:Option<BTreeMap<Goal,K>>,
}
impl<K:Copy+Ord> Default for Council<K> {fn default()->Self{Self::new(1024)}}
impl<K:Copy+Ord> Council<K> {
    pub fn new(history_capacity:usize)->Self {
        Self{scope:Scope::default(),mandates:Mandates::new(history_capacity),
            records:BTreeMap::new(),expired:BTreeMap::new(),portfolio:None}
    }
    pub fn mandates(&self)->&Mandates<NeedKey>{&self.mandates}
    pub fn records(&self)->impl Iterator<Item=&Record<K>>+'_ {self.records.values()}
    pub fn scope(&self)->Scope{self.scope}
    pub fn demand(&self,now:Tick,goal:Goal)->Option<DemandRef>{
        let decision=self.records.get(&goal)?.decision?;
        let d=DemandRef{decision,slot:0};
        self.mandates.requirement(now,d).map(|_|d)
    }
    /// Last exact L1 identity for a live or expired-but-still-selected goal.
    pub fn review_reference(&self,goal:Goal)->Option<DecisionRef>{
        self.records.get(&goal)?.decision.or_else(||self.expired.get(&goal).copied())
    }
    /// Can this exact L2 escalation be considered? This is not approval.
    pub fn review_identity(&self,goal:Goal,expected:DecisionRef)->bool{
        self.records.get(&goal).is_some_and(|r|
            r.decision==Some(expected)||self.expired.get(&goal)==Some(&expected))
    }
    /// An exact authorization check; L2 must ALSO check spatial qualification,
    /// gap, stock leases, count/cost ceiling, live scope and native admission.
    pub fn allows_product(&self,now:Tick,d:DemandRef,product:K,price:u64)->bool {
        if !self.scope.production||d.slot!=0||self.mandates.requirement(now,d)
            .is_none_or(|r|r.production.is_none()){return false;}
        self.records.values().any(|r|r.decision==Some(d.decision)
            &&self.portfolio.as_ref().is_none_or(|selected|r.need.max_new>0&&selected.get(&r.need.goal)==Some(&product))
            && r.substitutes.iter().any(|s|s.product==product&&price<=s.max_price))
    }
    fn grant(p:&Proposal<K>,scope:Scope,funds:u64)->(Option<PurchaseAllowance>,Vec<Substitute<K>>) {
        let qty=p.need.threshold.saturating_sub(p.stock_hint).min(p.need.max_new);
        if !scope.production||qty==0{return (None,Vec::new());}
        let mut candidates:Vec<_>=p.products.iter().copied().filter(|v|
            v.readiness==Readiness::Ready && v.price<=funds
            &&p.need.window.is_none_or(|t|v.base_ticks.is_some_and(|b|b<t))).collect();
        candidates.sort_by_key(|v|(std::cmp::Reverse(v.suitability),v.price,v.base_ticks,v.key));
        let mut chosen=Vec::new();
        let mut unit_ceiling=0;
        for c in candidates {
            if chosen.len()>=3 {break;}
            if chosen.iter().any(|s:&Substitute<K>|s.product==c.key){continue;}
            unit_ceiling=unit_ceiling.max(c.price);
            chosen.push(Substitute{product:c.key,max_price:c.price});
        }
        if chosen.is_empty(){return (None,chosen);}
        let count=if unit_ceiling==0{qty}
            else{qty.min(u32::try_from(funds/unit_ceiling).unwrap_or(u32::MAX))};
        if count==0{return (None,Vec::new());}
        (Some(PurchaseAllowance{quantity:count,total_cost:unit_ceiling*u64::from(count)}),chosen)
    }
    fn publish(&mut self,now:Tick,p:&Proposal<K>,previous:Option<DecisionRef>,cause:DecisionCause,
        allowance:Option<PurchaseAllowance>,substitutes:Vec<Substitute<K>>,retained_deadline:Option<Tick>)->Result<Change,Error>{
        let deadline=retained_deadline.or_else(||p.need.window.and_then(|w|now.checked_add(w)));
        if p.need.window.is_some()&&deadline.is_none(){return Err(Error::InvalidRequirement);}
        let req=Requirement{slot:0,key:p.need.key,threshold:p.need.threshold,deadline,
            purpose:p.need.purpose,production:allowance};
        // Prefer a differential L2/L3 change over rebuilding every live
        // member when the marginal work is just a roster resize.
        let quota_work=self.records.get(&p.need.goal).filter(|r|
            r.decision==previous&&r.deadline==deadline&&cause==DecisionCause::ChangedEvidence)
            .and_then(|r|crate::operation::QuotaWork::quote(r.need,p.need));
        let id=if let Some(old)=previous {self.mandates.revise(now,old,cause,&[req])?}
            else{self.mandates.publish(now,cause,&[req])?};
        if let Some((old,work))=previous.zip(quota_work){
            self.mandates.mark_quota_work(now,DemandRef{decision:old,slot:0},
                DemandRef{decision:id,slot:0},work);
        }
        self.expired.remove(&p.need.goal);
        self.records.insert(p.need.goal,Record{need:p.need,decision:Some(id),deadline,
            allowance,substitutes,stock_hint:p.stock_hint,candidates:p.products.clone(),granted:allowance.is_some()});
        Ok(Change{goal:p.need.goal,previous,current:Some(id),cause})
    }
    /// Reconcile an entire L1 decision epoch (not sparse updates). The cash
    /// envelope is an authorization ceiling for new tranches; no wallet is
    /// held or debited here. Existing live tranches are not renewed by polling,
    /// fluctuating prices, cash, or an unchanged observed stock count.
    pub fn reconcile(&mut self,now:Tick,scope:Scope,proposals:&[Proposal<K>],
        funds:u64)->Vec<Change> {
        self.reconcile_completed(now,scope,proposals,funds,&[])
    }
    pub fn reconcile_completed(&mut self,now:Tick,scope:Scope,proposals:&[Proposal<K>],
        funds:u64,completed:&[Goal])->Vec<Change>{
        self.reconcile_with_usage(now,scope,proposals,funds,completed,&BTreeMap::new())
    }
    /// Actual approvals already consumed by L2 do not hold back the same
    /// money a second time: native debt is already in the host wallet quote.
    pub fn reconcile_with_usage(&mut self,now:Tick,scope:Scope,proposals:&[Proposal<K>],
        funds:u64,completed:&[Goal],usage:&BTreeMap<DecisionRef,(u32,u64)>)->Vec<Change>{
        self.reconcile_selected(now,scope,proposals,funds,completed,usage,None)
    }
    /// Explicit L1 portfolio selection can change an exact product. Ordinary
    /// candidate polling must never implicitly renew a previous allowance.
    pub fn reconcile_selected(&mut self,now:Tick,scope:Scope,proposals:&[Proposal<K>],
        funds:u64,completed:&[Goal],usage:&BTreeMap<DecisionRef,(u32,u64)>,
        selected:Option<Goal>)->Vec<Change>{
        self.reconcile_batch(now,scope,proposals,funds,completed,usage,&selected.into_iter().collect())
    }
    /// Explicit first-step authorizations across independent native lines.
    pub fn reconcile_batch(&mut self,now:Tick,scope:Scope,proposals:&[Proposal<K>],
        funds:u64,completed:&[Goal],usage:&BTreeMap<DecisionRef,(u32,u64)>,
        purchases:&BTreeSet<Goal>)->Vec<Change>{
        self.reconcile_inner(now,scope,proposals,funds,completed,usage,purchases,None)
    }
    /// AP069: an explicit portfolio selection authorizes one *current*
    /// first step; deferral must not erase the policy need or churn its lease.
    /// A spent tranche may be renewed only by a fresh same-demand L2 gap,
    /// current L1 product selection, and the shared authorization envelope.
    pub fn reconcile_portfolio(&mut self,now:Tick,scope:Scope,proposals:&[Proposal<K>],
        funds:u64,completed:&[Goal],usage:&BTreeMap<DecisionRef,(u32,u64)>,
        purchases:&BTreeMap<Goal,K>,reports:&BTreeMap<Goal,SupplyReport>)->Vec<Change>{
        let goals=purchases.keys().copied().collect();
        self.reconcile_inner(now,scope,proposals,funds,completed,usage,&goals,Some((reports,purchases)))
    }
    fn reconcile_inner(&mut self,now:Tick,scope:Scope,proposals:&[Proposal<K>],
        mut funds:u64,completed:&[Goal],usage:&BTreeMap<DecisionRef,(u32,u64)>,
        purchases:&BTreeSet<Goal>,portfolio:Option<(&BTreeMap<Goal,SupplyReport>,&BTreeMap<Goal,K>)>)->Vec<Change>{
        let portfolio_changed=self.portfolio.is_some()!=portfolio.is_some();
        self.portfolio=portfolio.map(|(_,selected)|(*selected).clone());
        let reports=portfolio.map(|(reports,_)|reports);
        let previous_scope=self.scope;self.scope=scope;
        let scope_changed=previous_scope!=scope;
        let mut changes=Vec::new();
        let mut multiplicity=BTreeMap::<Goal,usize>::new();
        for p in proposals{*multiplicity.entry(p.need.goal).or_default()+=1;}
        let mut rows:Vec<_>=proposals.iter().filter(|p|p.need.threshold>0&&p.need.permitted(scope)
            &&p.need.window.is_none_or(|w|w>0&&now.checked_add(w).is_some())
            &&multiplicity.get(&p.need.goal)==Some(&1)).collect();
        rows.sort_by_key(|p|(std::cmp::Reverse(p.need.priority),p.need.goal));
        let selected:BTreeSet<_>=rows.iter().map(|p|p.need.goal).collect();
        let remove:Vec<_>=self.records.keys().copied().filter(|g|!selected.contains(g)).collect();
        for g in remove {
            if let Some(old)=self.records.remove(&g) {
                if let Some(id)=old.decision{
                    let cause=if !old.need.permitted(scope){DecisionCause::AuthorizationChanged}
                        else if completed.contains(&g){DecisionCause::GoalSatisfied}else{DecisionCause::ChangedEvidence};
                    if self.mandates.revoke(now,id,cause).is_ok(){changes.push(Change{goal:g,previous:Some(id),current:None,cause});}
                }
            }
            self.expired.remove(&g);
        }
        for p in rows {
            let g=p.need.goal;
            let existing=self.records.get(&g);
            let mut tranche=(*p).clone();
            let selected=purchases.contains(&g);
            let strict=reports.is_some();
            let same=existing.is_some_and(|r|if strict{r.need.same_duty(p.need)}else{r.need==p.need});
            let authority_changed=previous_scope.production!=scope.production||portfolio_changed;
            let expired=existing.is_some_and(|r|r.deadline.is_some_and(|d|now>=d));
            // A new purchase tranche under the same live duty must use the
            // existing absolute horizon, not restart the task's clock.
            let retained_deadline=if strict&&same&&!authority_changed&&!scope_changed&&!expired{
                existing.and_then(|r|r.deadline)
            }else{None};
            let report=existing.and_then(|r|r.decision).and_then(|decision|
                reports.and_then(|rows|rows.get(&g)).copied()
                    .filter(|r|r.current(now,DemandRef{decision,slot:0},p.need)));
            if strict {
                tranche.need.max_new=if selected{tranche.need.max_new.min(1)}else{0};
                if let Some(deadline)=retained_deadline{
                    tranche.need.window=Some(deadline-now);
                }
                tranche.products.retain(|c|self.portfolio.as_ref().and_then(|p|p.get(&g))==Some(&c.key));
                // A current L2 allocation may cover more than the L1 quote,
                // including actual in-flight supply. Never grant against it.
                if let Some(r)=report {
                    tranche.stock_hint=tranche.stock_hint.max(r.covered());
                }
            }
            let (allowance,subs)=Self::grant(&tranche,scope,funds);
            if same&&!authority_changed&&expired {
                let old=self.records.get_mut(&g).expect("record");
                if let Some(id)=old.decision.take(){
                    if self.mandates.revoke(now,id,DecisionCause::ChangedEvidence).is_ok(){
                        self.expired.insert(g,id);
                        changes.push(Change{goal:g,previous:Some(id),current:None,cause:DecisionCause::ChangedEvidence});
                    }
                }
                old.allowance=None;old.substitutes.clear();old.need.max_new=p.need.max_new;
                old.stock_hint=p.stock_hint;old.candidates=p.products.clone();
                continue;
            }
            // First funded/qualified tranche when an active decision has
            // never granted one is a positive new L1 choice. A previously
            // granted (possibly consumed) tranche cannot be silently reset.
            let first_grant=existing.is_some_and(|r|r.decision.is_some()&&!r.granted&&allowance.is_some());
            // A genuine new selected exact substitute is a changed L1
            // choice, not an L2 retry or a silent edit of an old allowance.
            let substitute_changed=purchases.contains(&g)&&existing.is_some_and(|r|r.granted&&allowance.is_some()
                &&!subs.is_empty()&&!subs.iter().any(|s|r.substitutes.iter().any(|old|old.product==s.product)));
            let replenishment=strict&&selected&&allowance.is_some()
                &&report.is_some_and(SupplyReport::can_replenish)
                &&existing.is_some_and(|r|r.decision.is_some()&&r.granted
                    &&(r.allowance.is_none()||r.allowance.is_some_and(|a|{
                        let (n,c)=r.decision.and_then(|d|usage.get(&d).copied()).unwrap_or_default();
                        n>=a.quantity||c.saturating_add(subs.first().map_or(0,|s|s.max_price))>a.total_cost
                    })));
            // The quote may disappear even though the exact same force
            // duty is still needed. Only a real new grant, changed duty
            // or authority change publishes a new decision revision.
            let purchase_ready=allowance.is_some();
            if !same||authority_changed||first_grant||substitute_changed||replenishment {
                let old=existing.and_then(|r|r.decision);
                let cause=if scope_changed||portfolio_changed {DecisionCause::AuthorizationChanged}
                    else if existing.is_none(){DecisionCause::StrategicChoice}else{DecisionCause::ChangedEvidence};
                if let Ok(change)=self.publish(now,p,old,cause,allowance,subs,retained_deadline) {changes.push(change);}
            }else if let Some(old)=self.records.get_mut(&g){
                old.need.max_new=p.need.max_new;old.stock_hint=p.stock_hint;old.candidates=p.products.clone();
            }
            // No grant or no current qualified portfolio choice means no
            // new approval, even through L2's direct Mandates reference.
            // A resumed original ceiling still includes all past usage.
            if strict{
                if let Some(r)=self.records.get(&g){
                    if let Some(decision)=r.decision{
                        let enabled=scope.production&&selected&&p.need.max_new>0&&purchase_ready
                            &&r.substitutes.iter().any(|s|self.portfolio.as_ref()
                                .and_then(|choices|choices.get(&g))==Some(&s.product));
                        let _=self.mandates.set_purchase_enabled(now,DemandRef{decision,slot:0},enabled);
                    }
                }
            }
            // Do not confuse an unused authorization with actual cash debt.
            // Only count still-needed live ceilings against this epoch's
            // proposal envelope; AP032 reconciles real liabilities separately.
            if p.stock_hint<p.need.threshold&&(!strict||selected) {
                if let Some(r)=self.records.get(&g){
                    if !strict||r.decision.is_some_and(|decision|self.mandates.requirement(now,
                        DemandRef{decision,slot:0}).is_some_and(|row|row.production.is_some())){
                        funds=funds.saturating_sub(remaining_ceiling(r,usage));
                    }
                }
            }
        }
        changes
    }
    /// An expired use-duty still desired by L1 may be renewed for known
    /// stock or outstanding delivery without a new purchase tranche. A
    /// separate later review is needed for an uncovered acquisition gap.
    pub fn renew_duty(&mut self,now:Tick,scope:Scope,p:&Proposal<K>,request:Review)
        ->Result<Change,Error>{
        if scope!=self.scope||!p.need.permitted(scope)||request.reason!=ReviewReason::Deadline{
            return Err(Error::Unauthorized);
        }
        let old=self.records.get(&p.need.goal).ok_or(Error::StaleDecision)?;
        if !self.review_identity(p.need.goal,request.expected){return Err(Error::StaleDecision);}
        if old.need.key!=p.need.key||old.need.threshold!=p.need.threshold{
            return Err(Error::InvalidRequirement);
        }
        if old.deadline.is_none_or(|d|now<d)
            ||(request.unallocated==0&&request.pending==0&&p.need.max_new!=0
                &&self.portfolio.as_ref().is_none_or(|selected|selected.contains_key(&p.need.goal))){
            return Err(Error::Unauthorized);
        }
        let active=old.decision;
        let mut change=self.publish(now,p,active,DecisionCause::ChangedEvidence,None,Vec::new(),None)?;
        if let Some(r)=self.records.get_mut(&p.need.goal){r.granted=true;}
        change.previous=Some(request.expected);
        Ok(change)
    }

    /// Explicit conditional escalation. L1 must call this after considering
    /// the changed facts and trade-off; L2's request alone cannot renew it.
    /// Reject stale revision, known free stock, or gap covered by in-flight
    /// supply. This does not cancel or transfer any real native purchase.
    pub fn authorize_review(&mut self,now:Tick,scope:Scope,p:&Proposal<K>,request:Review,
        funds:u64)->Result<Change,Error>{
        if scope!=self.scope||!p.need.permitted(scope)||!scope.production
            ||request.actual_gap<=request.pending||request.unallocated!=0
            ||self.portfolio.as_ref().is_some_and(|selected|!selected.contains_key(&p.need.goal)) {
            return Err(Error::Unauthorized);
        }
        let old=self.records.get(&p.need.goal).ok_or(Error::StaleDecision)?;
        let active=old.decision;
        if active!=Some(request.expected)&&self.expired.get(&p.need.goal)!=Some(&request.expected){
            return Err(Error::StaleDecision);
        }
        if old.need.key!=p.need.key||old.need.threshold!=p.need.threshold {
            return Err(Error::InvalidRequirement);
        }
        if request.reason==ReviewReason::Deadline&&old.deadline.is_none_or(|d|now<d){
            return Err(Error::Unauthorized);
        }
        let mut proposal=(*p).clone();
        // Clamp the explicit review to the uncovered, unallocated gap.
        let uncovered=(request.actual_gap-request.pending).min(proposal.need.threshold);
        proposal.need.max_new=proposal.need.max_new.min(uncovered);
        if let Some(selected)=&self.portfolio{
            proposal.need.max_new=proposal.need.max_new.min(1);
            proposal.products.retain(|c|selected.get(&p.need.goal)==Some(&c.key));
        }
        proposal.stock_hint=proposal.need.threshold.saturating_sub(uncovered);
        let (allowance,subs)=Self::grant(&proposal,scope,funds);
        if allowance.is_none(){return Err(Error::NoFunds);}
        // Keep the policy need unchanged, so the next periodic sample cannot
        // undo the review merely because the temporary tranche was smaller.
        let mut change=self.publish(now,p,active,DecisionCause::ResourceConflict,allowance,subs,None)?;
        change.previous=Some(request.expected);Ok(change)
    }
}

/// Remaining authorization reservation, not real native debt. Use only
/// immutable actual approval counts/costs supplied by the L2 ledger.
pub fn remaining_ceiling<K>(r:&Record<K>,usage:&BTreeMap<DecisionRef,(u32,u64)>)->u64{
    let Some(a)=r.allowance else{return 0;};
    let (n,c)=r.decision.and_then(|d|usage.get(&d).copied()).unwrap_or_default();
    if n>=a.quantity{0}else{a.total_cost.saturating_sub(c)}
}

#[cfg(test)]
mod tests;


#[cfg(test)]
mod specialist_stock_tests {
    use super::*;
    #[test]
    fn specialist_stock_never_creates_purchase_budget(){
        assert!(stock_breach_need(8,0).is_none());
        let n=stock_breach_need(8,6).unwrap();
        assert_eq!(n.goal,Goal::Breach(8));
        assert_eq!(n.threshold,3);
        assert_eq!(n.max_new,0);
        assert!(n.requires_forces);
    }
}
