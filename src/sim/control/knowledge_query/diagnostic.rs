//! L0-09: opt-in, bounded, caller-owned diagnostic evidence.
//! No history collector, command issuer, receipt drain, or authority owner.
//! A native dispatch and a later observed change are independent facts.

use super::{ActorState, AirSortieAdvice, Answer, Contact, Coverage, Evidence, MechanismDetail,
    MechanismQuestion, MechanismReport, NativeMissionState, Query, Stamp, ToolId};
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::command_feedback::{AttemptId, Execution, ExecutionStatus};
use crate::sim::control::observation::CurrentContact;
use crate::sim::mission::MissionType;

pub const DIAGNOSTIC_SAMPLE_WORK:usize=2;
pub const DIAGNOSTIC_COMPARE_WORK:usize=4;

/// Caller-assigned scope, NOT a native identity, nonce or authority token.
/// Change run on reload/restart/branch or feedback reset; change rules_epoch
/// on effective rules change, even when the inexpensive source hash agrees.
/// Change case_id when opening a new diagnostic episode. The generation is
/// the caller's already established native authority generation.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct DiagnosticContext {
    pub run_id:u64,
    pub rules_epoch:u64,
    pub case_id:u64,
    pub authority_generation:u64,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum DiagnosticCase {
    AirSortie{aircraft:u64,target:u64},
    Engineer{engineer:u64,building:u64},
    CarrierCombination{passenger:u64,carrier:u64},
    /// All L0-08 adapters can be sampled. Generic comparison does not
    /// reinterpret configured/conditional mechanism effects as live deltas.
    Mechanism{question:MechanismQuestion},
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ProbeStatus { Attempted(Coverage), SkippedBudget }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct DiagnosticProbeTrace {
    pub tool:ToolId,
    pub status:ProbeStatus,
    /// True only if a typed source payload exists, not an admission.
    /// For MechanismQuote, a report with detail=None is not a payload.
    pub payload_present:bool,
    /// Actual deducted nominal units, including nested calls, never CPU time.
    pub work_spent:usize,
}

#[derive(Debug,Clone)]
pub struct DiagnosticProbe<T> {
    pub trace:DiagnosticProbeTrace,
    /// None only if the planned probe was skipped. An attempted but missing
    /// source retains its Answer, including original stamp/evidence/coverage.
    pub answer:Option<Answer<T>>,
}
impl<T> DiagnosticProbe<T> {
    pub fn value(&self)->Option<&T> {self.answer.as_ref()?.value.as_ref()}
}

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct DiagnosticWork {
    pub header_work:usize,
    pub probe_work:usize,
    pub attempted:u32,
    pub complete:u32,
    pub partial:u32,
    pub unknown:u32,
    pub exhausted:u32,
    pub skipped_budget:u32,
    pub payloads:u32,
}
impl DiagnosticWork {
    pub fn total_work(&self)->usize {self.header_work.saturating_add(self.probe_work)}
    /// Caller-owned accumulation; saturating, no storage of old episodes.
    /// Counts samples supplied by the caller (including repeat samples).
    pub fn accumulate(&mut self, other:&Self) {
        self.header_work=self.header_work.saturating_add(other.header_work);
        self.probe_work=self.probe_work.saturating_add(other.probe_work);
        self.attempted=self.attempted.saturating_add(other.attempted);
        self.complete=self.complete.saturating_add(other.complete);
        self.partial=self.partial.saturating_add(other.partial);
        self.unknown=self.unknown.saturating_add(other.unknown);
        self.exhausted=self.exhausted.saturating_add(other.exhausted);
        self.skipped_budget=self.skipped_budget.saturating_add(other.skipped_budget);
        self.payloads=self.payloads.saturating_add(other.payloads);
    }
    fn add_probe(&mut self,t:DiagnosticProbeTrace) {
        self.probe_work+=t.work_spent;
        if t.payload_present {self.payloads+=1;}
        match t.status {
            ProbeStatus::SkippedBudget=>self.skipped_budget+=1,
            ProbeStatus::Attempted(c)=>{
                self.attempted+=1;
                match c {
                    Coverage::Complete=>self.complete+=1,
                    Coverage::Partial=>self.partial+=1,
                    Coverage::Unknown=>self.unknown+=1,
                    Coverage::BudgetExhausted=>self.exhausted+=1,
                }
            }
        }
    }
    fn coverage(&self)->Coverage {
        if self.exhausted>0 || self.skipped_budget>0 {Coverage::BudgetExhausted}
        else if self.payloads==0 {Coverage::Unknown}
        // A sample is an intentionally incomplete view of a lifecycle, never
        // complete causal coverage, including when all sources returned data.
        else {Coverage::Partial}
    }
}

#[derive(Debug,Clone)]
pub enum DiagnosticDetail {
    AirSortie {
        actor:DiagnosticProbe<ActorState>,
        target:DiagnosticProbe<Contact>,
        sortie:DiagnosticProbe<AirSortieAdvice>,
    },
    Engineer {
        actor:DiagnosticProbe<ActorState>,
        target:DiagnosticProbe<Contact>,
        mechanism:DiagnosticProbe<MechanismReport>,
    },
    CarrierCombination {
        passenger:DiagnosticProbe<ActorState>,
        carrier:DiagnosticProbe<ActorState>,
        mechanism:DiagnosticProbe<MechanismReport>,
    },
    Mechanism { mechanism:DiagnosticProbe<MechanismReport> },
}

/// Constructed only by diagnostic_sample; no references to a live world,
/// opaque cursor, ledger, or hidden foreign state survive in this owned sample.
#[derive(Debug,Clone)]
pub struct DiagnosticSample {
    context:DiagnosticContext,
    case:DiagnosticCase,
    stamp:Stamp,
    detail:DiagnosticDetail,
    work:DiagnosticWork,
}
impl DiagnosticSample {
    pub fn context(&self)->DiagnosticContext {self.context}
    pub fn case(&self)->DiagnosticCase {self.case}
    pub fn stamp(&self)->Stamp {self.stamp}
    pub fn detail(&self)->&DiagnosticDetail {&self.detail}
    pub fn work(&self)->DiagnosticWork {self.work}
}

fn probe<'a,'world,T>(
    q:&mut Query<'a,'world>, work:&mut DiagnosticWork, tool:ToolId,
    call:impl FnOnce(&mut Query<'a,'world>)->Answer<T>,
    payload:impl FnOnce(&T)->bool,
)->DiagnosticProbe<T> {
    if work.exhausted>0 {
        let trace=DiagnosticProbeTrace{tool,status:ProbeStatus::SkippedBudget,payload_present:false,work_spent:0};
        work.add_probe(trace);
        return DiagnosticProbe{trace,answer:None};
    }
    let before=q.remaining();
    let obs=q.obs;
    let a=obs.with_l0_advisor_dummy_scope(||call(q));
    debug_assert_eq!(a.tool,tool);
    let trace=DiagnosticProbeTrace{tool,status:ProbeStatus::Attempted(a.coverage),
        payload_present:a.value.as_ref().is_some_and(payload),work_spent:before-q.remaining()};
    work.add_probe(trace);
    DiagnosticProbe{trace,answer:Some(a)}
}

fn actor_probe(q:&mut Query<'_,'_>, work:&mut DiagnosticWork, actor:u64)->DiagnosticProbe<ActorState> {
    probe(q,work,ToolId::ActorState,|q|q.actor_state(actor),|_|true)
}
fn contact_probe(q:&mut Query<'_,'_>, work:&mut DiagnosticWork, target:u64)->DiagnosticProbe<Contact> {
    // Deliberately no Perception argument. Missing contact never means death.
    probe(q,work,ToolId::Contact,|q|q.contact(None,target),|c|matches!(c,Contact::Current(_)))
}
fn mechanism_probe(q:&mut Query<'_,'_>, work:&mut DiagnosticWork, question:MechanismQuestion)
    ->DiagnosticProbe<MechanismReport> {
    probe(q,work,ToolId::MechanismQuote,|q|q.mechanism_quote(question),|r|r.detail.is_some())
}

impl<'a,'world> Query<'a,'world> {
    pub fn diagnostic_sample(&mut self,context:DiagnosticContext,case:DiagnosticCase)->Answer<DiagnosticSample> {
        if !self.budget.take(DIAGNOSTIC_SAMPLE_WORK) {
            return self.answer(ToolId::DiagnosticSample,Evidence::Model,Coverage::BudgetExhausted,None);
        }
        let mut work=DiagnosticWork{header_work:DIAGNOSTIC_SAMPLE_WORK,..Default::default()};
        // Independent contact/own reads deliberately precede the heavier
        // mechanism probe. A consumed/missing actor need not obscure target
        // evidence; unknown is NOT an instruction to stop all other probes.
        let detail=match case {
            DiagnosticCase::AirSortie{aircraft,target}=>DiagnosticDetail::AirSortie{
                actor:actor_probe(self,&mut work,aircraft),
                target:contact_probe(self,&mut work,target),
                sortie:probe(self,&mut work,ToolId::AirSortieAdvice,
                    |q|q.air_sortie_advice(aircraft,target,&[],0),|_|true),
            },
            DiagnosticCase::Engineer{engineer,building}=>DiagnosticDetail::Engineer{
                actor:actor_probe(self,&mut work,engineer),
                target:contact_probe(self,&mut work,building),
                mechanism:mechanism_probe(self,&mut work,MechanismQuestion::Engineer{engineer,building}),
            },
            DiagnosticCase::CarrierCombination{passenger,carrier}=>DiagnosticDetail::CarrierCombination{
                passenger:actor_probe(self,&mut work,passenger),
                carrier:actor_probe(self,&mut work,carrier),
                mechanism:mechanism_probe(self,&mut work,MechanismQuestion::CarrierCombination{passenger,carrier}),
            },
            DiagnosticCase::Mechanism{question}=>DiagnosticDetail::Mechanism{
                mechanism:mechanism_probe(self,&mut work,question),
            },
        };
        self.answer(ToolId::DiagnosticSample,Evidence::Model,work.coverage(),
            Some(DiagnosticSample{context,case,stamp:self.stamp(),detail,work}))
    }
}

/// Bind a separately received native execution to the caller's expected
/// attempt ID. This can be done AFTER collecting the pre-dispatch sample.
/// Caller must supply a receipt from the same seat/run feedback lifetime.
#[derive(Debug,Clone,Copy)]
pub struct DiagnosticReceipt<'a> {
    pub expected_attempt:AttemptId,
    pub execution:&'a Execution,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReceiptMismatch { Owner, Attempt, Generation, Window, Command, UnsupportedCase }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReceiptLink {
    NotSupplied,
    Rejected(ReceiptMismatch),
    /// Native dispatch only. Neither Applied nor a later change establishes
    /// that this attempt caused that change.
    Matched{attempt:AttemptId,issued_at:u64,executed_at:u64,status:ExecutionStatus},
}

fn receipt_matches(case:DiagnosticCase, command:&Command)->bool {
    match (case,command) {
        (DiagnosticCase::AirSortie{aircraft,target},
         Command::Attack{attacker_id,target_id})=>aircraft==*attacker_id && target==*target_id,
        (DiagnosticCase::Engineer{engineer,building},
         Command::CaptureBuilding{engineer_id,target_building_id})=>
            engineer==*engineer_id && building==*target_building_id,
        // Native ClickedAction Enter uses null Target and object Destination.
        // Do not equate a generic MoveToObject / AttackMove with an Enter.
        (DiagnosticCase::CarrierCombination{passenger,carrier},
         Command::MegaMission{entity_id,mission:MissionType::Enter,target:None,
            destination:Some(TargetKind::Entity(dest))})=>passenger==*entity_id && carrier==*dest,
        _=>false,
    }
}
fn link_receipt(before:&DiagnosticSample, after:&DiagnosticSample, receipt:Option<DiagnosticReceipt<'_>>)->ReceiptLink {
    let Some(r)=receipt else{return ReceiptLink::NotSupplied;};
    let e=r.execution;
    let mismatch=if e.attempt.owner!=before.stamp.viewer {Some(ReceiptMismatch::Owner)}
    else if e.attempt.id!=r.expected_attempt {Some(ReceiptMismatch::Attempt)}
    else if e.attempt.authority!=before.context.authority_generation {Some(ReceiptMismatch::Generation)}
    else if e.attempt.issued_at<before.stamp.tick || e.tick<e.attempt.issued_at || e.tick>after.stamp.tick {
        Some(ReceiptMismatch::Window)
    } else if matches!(before.case,DiagnosticCase::Mechanism{..}) {Some(ReceiptMismatch::UnsupportedCase)}
    else if !receipt_matches(before.case,&e.command) {Some(ReceiptMismatch::Command)}
    else {None};
    if let Some(reason)=mismatch{return ReceiptLink::Rejected(reason);}
    ReceiptLink::Matched{attempt:e.attempt.id,issued_at:e.attempt.issued_at,executed_at:e.tick,status:e.status}
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum CompareStatus {
    Comparable, ContextMismatch, CaseMismatch, SeatMismatch, RuleSourceMismatch,
    NonIncreasingTick, AfterNotCurrent,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum DiagnosticField {
    ActorHealth, ActorCell, ActorMission, ActorInLimbo,
    TargetHealth, TargetOwnedByViewer,
    AirAmmo, AirRearmRemaining, AirRetainsRequestedTarget,
    PassengerLinkedToCarrier, CargoMember, GunnerWeaponNumber, GunnerTurretIndex,
    GunnerWeaponId,
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum DiagnosticValue {
    Signed(i32), Unsigned(u32), Cell(u16,u16), Flag(bool), Mission(NativeMissionState),
    Text(String),
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ChangeStatus { Changed, Unchanged, Unavailable, IdentityMismatch }
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct DiagnosticChange {
    pub field:DiagnosticField,
    pub before:Option<DiagnosticValue>,
    pub after:Option<DiagnosticValue>,
    pub status:ChangeStatus,
}
#[derive(Debug,Clone)]
pub struct DiagnosticComparison {
    pub status:CompareStatus,
    /// Rejected pairs expose no sample payload or receipt details.
    pub receipt:ReceiptLink,
    pub changes:Vec<DiagnosticChange>,
    /// False for the generic adapter case: source payloads can be inspected
    /// separately, but no automatic live-effect delta mapping is defined.
    pub typed_delta_supported:bool,
    pub work_spent:usize,
}

fn row(rows:&mut Vec<DiagnosticChange>,field:DiagnosticField,before:Option<DiagnosticValue>,
       after:Option<DiagnosticValue>,identity_matches:bool) {
    let status=if !identity_matches {ChangeStatus::IdentityMismatch}
    else {match (&before,&after) {
        (Some(a),Some(b)) if a==b=>ChangeStatus::Unchanged,
        (Some(_),Some(_))=>ChangeStatus::Changed,
        _=>ChangeStatus::Unavailable,
    }};
    rows.push(DiagnosticChange{field,before,after,status});
}
fn actor_identity(a:Option<&ActorState>,b:Option<&ActorState>)->bool {
    match (a,b) {(Some(a),Some(b))=>a.actor==b.actor && a.type_id==b.type_id,_=>true}
}
fn actor_rows(rows:&mut Vec<DiagnosticChange>,a:Option<&ActorState>,b:Option<&ActorState>) {
    use DiagnosticField as F;
    use DiagnosticValue as V;
    let same=actor_identity(a,b);
    row(rows,F::ActorHealth,a.and_then(|a|a.health).map(V::Signed),b.and_then(|b|b.health).map(V::Signed),same);
    row(rows,F::ActorCell,a.and_then(|a|a.cell).map(|(x,y)|V::Cell(x,y)),
        b.and_then(|b|b.cell).map(|(x,y)|V::Cell(x,y)),same);
    row(rows,F::ActorMission,a.and_then(|a|a.mission).map(V::Mission),b.and_then(|b|b.mission).map(V::Mission),same);
    row(rows,F::ActorInLimbo,a.and_then(|a|a.in_limbo).map(V::Flag),b.and_then(|b|b.in_limbo).map(V::Flag),same);
}
fn current(p:&DiagnosticProbe<Contact>)->Option<&CurrentContact> {
    match p.value()? {Contact::Current(c)=>Some(c),Contact::Remembered(_)=>None}
}
fn target_rows(rows:&mut Vec<DiagnosticChange>,a:Option<&CurrentContact>,b:Option<&CurrentContact>) {
    use DiagnosticField as F;
    use DiagnosticValue as V;
    let same=match (a,b) {(Some(a),Some(b))=>a.actor==b.actor && a.type_id==b.type_id,_=>true};
    row(rows,F::TargetHealth,a.map(|a|V::Signed(a.health)),b.map(|b|V::Signed(b.health)),same);
    row(rows,F::TargetOwnedByViewer,a.map(|a|V::Flag(a.own)),b.map(|b|V::Flag(b.own)),same);
}
fn finite_ammo(a:Option<i32>)->Option<DiagnosticValue> {
    a.filter(|&v|v>=0).map(DiagnosticValue::Signed)
}
fn air_rows(rows:&mut Vec<DiagnosticChange>,target:u64,a:Option<&AirSortieAdvice>,b:Option<&AirSortieAdvice>) {
    use DiagnosticField as F;
    use DiagnosticValue as V;
    let same=actor_identity(a.map(|a|&a.actor),b.map(|b|&b.actor));
    let a=a.and_then(|a|a.cycle.as_ref());
    let b=b.and_then(|b|b.cycle.as_ref());
    row(rows,F::AirAmmo,finite_ammo(a.and_then(|c|c.ammo)),finite_ammo(b.and_then(|c|c.ammo)),same);
    row(rows,F::AirRearmRemaining,a.map(|c|V::Unsigned(c.remaining_ticks)),b.map(|c|V::Unsigned(c.remaining_ticks)),same);
    row(rows,F::AirRetainsRequestedTarget,a.map(|c|V::Flag(c.target==Some(TargetKind::Entity(target)))),
        b.map(|c|V::Flag(c.target==Some(TargetKind::Entity(target)))),same);
}
fn combination(p:&DiagnosticProbe<MechanismReport>)->Option<&super::CombinationQuote> {
    match p.value()?.detail.as_ref()? {MechanismDetail::CarrierCombination(c)=>Some(c),_=>None}
}
fn carrier_rows(rows:&mut Vec<DiagnosticChange>,a:Option<&super::CombinationQuote>,b:Option<&super::CombinationQuote>) {
    use DiagnosticField as F;
    use DiagnosticValue as V;
    let same=actor_identity(a.map(|c|&c.transport.passenger),b.map(|c|&c.transport.passenger))
        && actor_identity(a.map(|c|&c.transport.carrier),b.map(|c|&c.transport.carrier));
    row(rows,F::PassengerLinkedToCarrier,a.map(|c|V::Flag(c.transport.linked_to_carrier)),
        b.map(|c|V::Flag(c.transport.linked_to_carrier)),same);
    row(rows,F::CargoMember,a.and_then(|c|c.transport.cargo_member).map(V::Flag),
        b.and_then(|c|c.transport.cargo_member).map(V::Flag),same);
    let a=a.and_then(|c|c.gunner_mode.as_ref());
    let b=b.and_then(|c|c.gunner_mode.as_ref());
    row(rows,F::GunnerWeaponNumber,a.map(|c|V::Signed(c.current_weapon_number)),
        b.map(|c|V::Signed(c.current_weapon_number)),same);
    row(rows,F::GunnerTurretIndex,a.map(|c|V::Signed(c.current_turret_index)),
        b.map(|c|V::Signed(c.current_turret_index)),same);
    row(rows,F::GunnerWeaponId,a.and_then(|c|c.current_weapon.as_ref()).map(|w|V::Text(w.id.clone())),
        b.and_then(|c|c.current_weapon.as_ref()).map(|w|V::Text(w.id.clone())),same);
}
fn compare_status(now:Stamp,a:&DiagnosticSample,b:&DiagnosticSample)->CompareStatus {
    if a.context!=b.context {CompareStatus::ContextMismatch}
    else if a.case!=b.case {CompareStatus::CaseMismatch}
    else if a.stamp.viewer!=b.stamp.viewer || now.viewer!=b.stamp.viewer {CompareStatus::SeatMismatch}
    else if a.stamp.rule_source_hash!=b.stamp.rule_source_hash || now.rule_source_hash!=b.stamp.rule_source_hash {
        CompareStatus::RuleSourceMismatch
    }
    else if a.stamp.tick>=b.stamp.tick {CompareStatus::NonIncreasingTick}
    else if now!=b.stamp {CompareStatus::AfterNotCurrent}
    else {CompareStatus::Comparable}
}
impl<'a,'world> Query<'a,'world> {
    /// Compares historical endpoints, NOT a merged current-world query.
    /// No live actor lookup is performed here. Caller owns lifetime/epoch
    /// validation beyond the cheap native stamp. Intermediate events, lost
    /// visibility, and same-tick changes cannot be reconstructed.
    pub fn diagnostic_compare(&mut self,before:&DiagnosticSample,after:&DiagnosticSample,
        receipt:Option<DiagnosticReceipt<'_>>)->Answer<DiagnosticComparison> {
        if !self.budget.take(DIAGNOSTIC_COMPARE_WORK) {
            return self.answer(ToolId::DiagnosticCompare,Evidence::Model,Coverage::BudgetExhausted,None);
        }
        let status=compare_status(self.stamp(),before,after);
        let mut result=DiagnosticComparison{status,receipt:ReceiptLink::NotSupplied,
            changes:Vec::new(),typed_delta_supported:false,work_spent:DIAGNOSTIC_COMPARE_WORK};
        if status!=CompareStatus::Comparable {
            return self.answer(ToolId::DiagnosticCompare,Evidence::Model,Coverage::Unknown,Some(result));
        }
        result.receipt=link_receipt(before,after,receipt);
        result.typed_delta_supported=true;
        match (&before.detail,&after.detail) {
            (DiagnosticDetail::AirSortie{actor:a,target:t,sortie:s},
             DiagnosticDetail::AirSortie{actor:b,target:u,sortie:r})=>{
                actor_rows(&mut result.changes,a.value(),b.value());
                target_rows(&mut result.changes,current(t),current(u));
                if let DiagnosticCase::AirSortie{target,..}=before.case {
                    air_rows(&mut result.changes,target,s.value(),r.value());
                }
            }
            (DiagnosticDetail::Engineer{actor:a,target:t,..},DiagnosticDetail::Engineer{actor:b,target:u,..})=>{
                actor_rows(&mut result.changes,a.value(),b.value());
                target_rows(&mut result.changes,current(t),current(u));
            }
            (DiagnosticDetail::CarrierCombination{passenger:a,mechanism:m,..},
             DiagnosticDetail::CarrierCombination{passenger:b,mechanism:n,..})=>{
                actor_rows(&mut result.changes,a.value(),b.value());
                carrier_rows(&mut result.changes,combination(m),combination(n));
            }
            _=>result.typed_delta_supported=false,
        }
        // Unavailable endpoints never turn into "unchanged." Even a complete
        // endpoint pair cannot establish the cause or completion of an action.
        let coverage=if result.changes.iter().any(|c|matches!(c.status,ChangeStatus::Changed|ChangeStatus::Unchanged))
            || matches!(result.receipt,ReceiptLink::Matched{..}) {Coverage::Partial} else {Coverage::Unknown};
        self.answer(ToolId::DiagnosticCompare,Evidence::Model,coverage,Some(result))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::command_feedback::Attempt;
    use crate::sim::control::knowledge_query::{QueryBudget,ActionCheck,registry};
    use crate::sim::control::observation::Observation;

    fn rules()->RuleSet {
        RuleSet::from_ini(&clear_ground_ini(concat!(
            "[InfantryTypes]\n0=ENGMOD\n1=RIDER\n",
            "[VehicleTypes]\n0=HULL\n",
            "[AircraftTypes]\n0=PLANEMOD\n",
            "[BuildingTypes]\n0=HOST\n1=PADMOD\n",
            "[ENGMOD]\nStrength=100\nSpeed=4\nEngineer=yes\n",
            "[RIDER]\nStrength=100\nSpeed=4\nSize=1\n",
            "[HULL]\nStrength=400\nSpeed=6\nPassengers=3\nSizeLimit=2\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[HOST]\nStrength=500\nRepairable=yes\nCapturable=yes\nFoundation=1x1\n",
            "[PADMOD]\nStrength=500\nFoundation=1x1\nNumberOfDocks=1\nFactory=AircraftType\n",
            "[PLANEMOD]\nStrength=100\nSpeed=10\nAmmo=4\nLandable=yes\nAirportBound=yes\nDock=PADMOD\n",
            "Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
        ))).expect("diagnostic test rules")
    }
    fn context()->DiagnosticContext {
        DiagnosticContext{run_id:1,rules_epoch:2,case_id:3,authority_generation:4}
    }
    fn missing()->DiagnosticCase {
        DiagnosticCase::Engineer{engineer:u64::MAX,building:u64::MAX-1}
    }
    fn change(rows:&[DiagnosticChange],field:DiagnosticField)->&DiagnosticChange {
        rows.iter().find(|r|r.field==field).expect("diagnostic row")
    }

    #[test]
    fn l0_09_work_budget_and_unknown_probes_are_separate() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA901);
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(1));
        let a=q.diagnostic_sample(context(),missing());
        assert_eq!(a.coverage,Coverage::BudgetExhausted);
        assert!(a.value.is_none());
        assert_eq!(q.remaining(),1);
        let mut q=Query::new(&obs,&r,QueryBudget::new(DIAGNOSTIC_SAMPLE_WORK));
        let a=q.diagnostic_sample(context(),missing());
        assert_eq!(a.coverage,Coverage::BudgetExhausted);
        let s=a.value.unwrap();
        assert_eq!(s.work().exhausted,1);
        assert_eq!(s.work().skipped_budget,2);
        assert_eq!(s.work().total_work(),DIAGNOSTIC_SAMPLE_WORK);
        assert_eq!(q.remaining(),0);
        let DiagnosticDetail::Engineer{actor,target,mechanism}=s.detail() else{panic!("engineer");};
        assert_eq!(actor.trace.status,ProbeStatus::Attempted(Coverage::BudgetExhausted));
        assert!(actor.answer.is_some());
        assert_eq!(target.trace.status,ProbeStatus::SkippedBudget);
        assert!(mechanism.answer.is_none());

        let mut q=Query::new(&obs,&r,QueryBudget::new(128));
        let a=q.diagnostic_sample(context(),missing());
        assert_eq!(a.coverage,Coverage::Unknown);
        let s=a.value.unwrap();
        assert_eq!(s.work().attempted,3);
        assert_eq!(s.work().unknown,3);
        assert_eq!(s.work().payloads,0);
        assert_eq!(s.work().total_work(),128-q.remaining());
        let DiagnosticDetail::Engineer{mechanism,..}=s.detail() else{panic!("engineer");};
        assert!(mechanism.value().is_some());
        assert!(!mechanism.trace.payload_present);
        assert!(mechanism.value().unwrap().detail.is_none());
        let mut totals=DiagnosticWork::default();
        totals.accumulate(&s.work());
        totals.accumulate(&s.work());
        assert_eq!(totals.attempted,6);
        assert_eq!(totals.total_work(),s.work().total_work()*2);
    }

    #[test]
    fn l0_09_actual_sample_keeps_hidden_contact_unknown_and_dummy_unchanged() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA902);
        sim.intern_rule_type_ids(&r);
        sim.resolve_type_handles(&r);
        let owner=sim.interner.intern("Americans");
        let plane=sim.spawn_object_limbo_at_height("PLANEMOD","Americans",12,12,0,0,&r).unwrap();
        let engineer=sim.spawn_object("ENGMOD","Americans",10,10,0,&r).unwrap();
        let rider=sim.spawn_object("RIDER","Americans",11,10,0,&r).unwrap();
        let hull=sim.spawn_object("HULL","Americans",13,10,0,&r).unwrap();
        let target=sim.spawn_object("HOST","Russians",24,24,0,&r).unwrap();
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(10,10),(11,10),(12,12),(13,10)] {sim.fog.mark_visible_for_owner(owner,x,y);}
        let hash=sim.state_hash();
        let dummy=sim.resolved_terrain().unwrap().shared_cell_dummy();
        let words=dummy.state_words();
        let _guard=dummy.guard_canonical_writes();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(256));
        let mut totals=DiagnosticWork::default();
        for case in [
            DiagnosticCase::AirSortie{aircraft:plane,target},
            DiagnosticCase::Engineer{engineer,building:target},
            DiagnosticCase::CarrierCombination{passenger:rider,carrier:hull},
            DiagnosticCase::Mechanism{question:MechanismQuestion::Action{
                actor:engineer,action:ActionCheck::MoveCell{cell:(u16::MAX,u16::MAX)}}},
        ] {
            let s=q.diagnostic_sample(context(),case).value.unwrap();
            totals.accumulate(&s.work());
            match s.detail() {
                DiagnosticDetail::AirSortie{actor,target,sortie}=>{
                    assert!(actor.value().is_some());
                    assert!(target.value().is_none());
                    let quote=sortie.value().unwrap();
                    assert!(quote.target.is_none());
                    assert!(quote.fire_admission.is_none());
                    assert_eq!(quote.cycle.unwrap().ammo,Some(4));
                    assert!(quote.docks.is_empty());
                }
                DiagnosticDetail::Engineer{target,mechanism,..}=>{
                    assert!(target.value().is_none());
                    assert!(mechanism.value().unwrap().detail.is_none());
                }
                DiagnosticDetail::CarrierCombination{mechanism,..}=>{
                    let c=combination(mechanism).expect("own combination");
                    assert!(!c.transport.linked_to_carrier);
                    assert_eq!(c.transport.cargo_member,Some(false));
                }
                DiagnosticDetail::Mechanism{mechanism}=>assert!(mechanism.answer.is_some()),
            }
        }
        assert_eq!(totals.total_work(),256-q.remaining());
        // AirSortieAdvice obtains the owned aircraft before its nested
        // weapon_cycle. A budget stop must keep that partial payload.
        let mut short=Query::new(&obs,&r,QueryBudget::new(7));
        let partial=short.diagnostic_sample(context(),DiagnosticCase::AirSortie{aircraft:plane,target});
        assert_eq!(partial.coverage,Coverage::BudgetExhausted);
        let partial=partial.value.unwrap();
        assert_eq!(partial.work().total_work(),7);
        assert_eq!(partial.work().exhausted,1);
        let DiagnosticDetail::AirSortie{sortie,..}=partial.detail() else{panic!("air");};
        assert!(sortie.trace.payload_present);
        assert_eq!(sortie.trace.status,ProbeStatus::Attempted(Coverage::BudgetExhausted));
        assert!(sortie.value().unwrap().cycle.is_none());
        assert_eq!(dummy.state_words(),words);
        assert_eq!(sim.state_hash(),hash);
    }

    #[test]
    fn l0_09_cross_frame_contact_loss_is_not_destruction_or_capture() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA903);
        sim.intern_rule_type_ids(&r);
        sim.resolve_type_handles(&r);
        let owner=sim.interner.intern("Americans");
        let engineer=sim.spawn_object("ENGMOD","Americans",10,10,0,&r).unwrap();
        let target=sim.spawn_object("HOST","Russians",20,20,0,&r).unwrap();
        let case=DiagnosticCase::Engineer{engineer,building:target};
        sim.session.set_tick_for_test(10);
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(10,10),(20,20)] {sim.fog.mark_visible_for_owner(owner,x,y);}
        let before={
            let obs=Observation::new(&sim,owner);
            let mut q=Query::new(&obs,&r,QueryBudget::new(128));
            q.diagnostic_sample(context(),case).value.unwrap()
        };
        sim.session.set_tick_for_test(12);
        sim.fog=crate::sim::vision::FogState::new(32,32);
        sim.fog.mark_visible_for_owner(owner,10,10);
        let hash=sim.state_hash();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(128));
        let after=q.diagnostic_sample(context(),case).value.unwrap();
        let receipt=Execution{attempt:Attempt{id:AttemptId(3),owner,issued_at:10,authority:4},
            tick:11,command:Command::CaptureBuilding{engineer_id:engineer,target_building_id:target},
            status:ExecutionStatus::Applied,product:None};
        let remaining=q.remaining();
        let c=q.diagnostic_compare(&before,&after,Some(DiagnosticReceipt{expected_attempt:AttemptId(3),execution:&receipt}))
            .value.unwrap();
        assert_eq!(remaining-q.remaining(),DIAGNOSTIC_COMPARE_WORK);
        assert_eq!(c.status,CompareStatus::Comparable);
        assert!(matches!(c.receipt,ReceiptLink::Matched{status:ExecutionStatus::Applied,..}));
        for field in [DiagnosticField::TargetHealth,DiagnosticField::TargetOwnedByViewer] {
            let v=change(&c.changes,field);
            assert_eq!(v.status,ChangeStatus::Unavailable);
            assert!(v.before.is_some());
            assert!(v.after.is_none());
        }
        assert_eq!(sim.state_hash(),hash);
    }

    #[test]
    fn l0_09_compare_checks_scope_tick_current_seat_and_budget_before_receipt() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA904);
        let owner=sim.interner.intern("Americans");
        let foreign=sim.interner.intern("Russians");
        sim.session.set_tick_for_test(10);
        let before={
            let obs=Observation::new(&sim,owner);
            let mut q=Query::new(&obs,&r,QueryBudget::new(128));
            let s=q.diagnostic_sample(context(),missing()).value.unwrap();
            assert_eq!(q.diagnostic_compare(&s,&s,None).value.unwrap().status,CompareStatus::NonIncreasingTick);
            s
        };
        sim.session.set_tick_for_test(20);
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(128));
        let after=q.diagnostic_sample(context(),missing()).value.unwrap();
        let mut other=after.clone();
        other.context.run_id+=1;
        assert_eq!(q.diagnostic_compare(&before,&other,None).value.unwrap().status,CompareStatus::ContextMismatch);
        other=after.clone();
        other.context.rules_epoch+=1;
        assert_eq!(q.diagnostic_compare(&before,&other,None).value.unwrap().status,CompareStatus::ContextMismatch);
        other=after.clone();
        other.case=DiagnosticCase::Mechanism{question:MechanismQuestion::Action{
            actor:0,action:ActionCheck::MoveCell{cell:(0,0)}}};
        assert_eq!(q.diagnostic_compare(&before,&other,None).value.unwrap().status,CompareStatus::CaseMismatch);
        other=after.clone();
        other.stamp.viewer=foreign;
        assert_eq!(q.diagnostic_compare(&before,&other,None).value.unwrap().status,CompareStatus::SeatMismatch);
        other=after.clone();
        other.stamp.rule_source_hash^=1;
        assert_eq!(q.diagnostic_compare(&before,&other,None).value.unwrap().status,CompareStatus::RuleSourceMismatch);
        other=after.clone();
        other.stamp.tick-=1;
        let c=q.diagnostic_compare(&before,&other,None).value.unwrap();
        assert_eq!(c.status,CompareStatus::AfterNotCurrent);
        assert!(c.changes.is_empty());
        let mut q=Query::new(&obs,&r,QueryBudget::new(DIAGNOSTIC_COMPARE_WORK-1));
        let a=q.diagnostic_compare(&before,&after,None);
        assert_eq!(a.coverage,Coverage::BudgetExhausted);
        assert!(a.value.is_none());
        assert_eq!(q.remaining(),DIAGNOSTIC_COMPARE_WORK-1);
    }

    #[test]
    fn l0_09_receipts_match_exact_attempt_owner_generation_window_and_command() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA905);
        let owner=sim.interner.intern("Americans");
        let foreign=sim.interner.intern("Russians");
        let case=DiagnosticCase::AirSortie{aircraft:8,target:9};
        sim.session.set_tick_for_test(10);
        let before={
            let obs=Observation::new(&sim,owner);
            let mut q=Query::new(&obs,&r,QueryBudget::new(128));
            q.diagnostic_sample(context(),case).value.unwrap()
        };
        sim.session.set_tick_for_test(20);
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(128));
        let after=q.diagnostic_sample(context(),case).value.unwrap();
        let good=Execution{attempt:Attempt{id:AttemptId(42),owner,issued_at:10,authority:4},
            tick:12,command:Command::Attack{attacker_id:8,target_id:9},
            status:ExecutionStatus::Refused,product:None};
        let check=|e:&Execution|link_receipt(&before,&after,Some(DiagnosticReceipt{expected_attempt:AttemptId(42),execution:e}));
        assert!(matches!(check(&good),ReceiptLink::Matched{status:ExecutionStatus::Refused,..}));
        let mut bad=good.clone();
        bad.attempt.owner=foreign;
        assert_eq!(check(&bad),ReceiptLink::Rejected(ReceiptMismatch::Owner));
        bad=good.clone();
        bad.attempt.id=AttemptId(43);
        assert_eq!(check(&bad),ReceiptLink::Rejected(ReceiptMismatch::Attempt));
        bad=good.clone();
        bad.attempt.authority=5;
        assert_eq!(check(&bad),ReceiptLink::Rejected(ReceiptMismatch::Generation));
        bad=good.clone();
        bad.tick=21;
        assert_eq!(check(&bad),ReceiptLink::Rejected(ReceiptMismatch::Window));
        bad=good.clone();
        bad.attempt.issued_at=9;
        assert_eq!(check(&bad),ReceiptLink::Rejected(ReceiptMismatch::Window));
        bad=good.clone();
        bad.tick=9;
        assert_eq!(check(&bad),ReceiptLink::Rejected(ReceiptMismatch::Window));
        bad=good.clone();
        bad.command=Command::Attack{attacker_id:8,target_id:10};
        assert_eq!(check(&bad),ReceiptLink::Rejected(ReceiptMismatch::Command));
        let carrier=DiagnosticCase::CarrierCombination{passenger:8,carrier:9};
        assert!(receipt_matches(carrier,&Command::clicked_mission(8,MissionType::Enter,TargetKind::Entity(9))));
        assert!(!receipt_matches(carrier,&Command::MoveToObject{entity_id:8,target_id:9}));
        assert!(!receipt_matches(carrier,&Command::clicked_mission(8,MissionType::Enter,TargetKind::Entity(10))));
    }

    #[test]
    fn l0_09_observed_owned_flag_and_ammo_sentinel_are_not_inferred_effects() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA906);
        let ty=sim.interner.intern("HOST");
        let before=CurrentContact{actor:1,cell:(10,10),type_id:ty,own:false,health:100};
        let after=CurrentContact{own:true,..before};
        let mut rows=Vec::new();
        target_rows(&mut rows,Some(&before),Some(&after));
        assert_eq!(change(&rows,DiagnosticField::TargetOwnedByViewer).status,ChangeStatus::Changed);
        assert_eq!(change(&rows,DiagnosticField::TargetHealth).status,ChangeStatus::Unchanged);
        rows.clear();
        let different=CurrentContact{actor:2,..after};
        target_rows(&mut rows,Some(&before),Some(&different));
        assert_eq!(change(&rows,DiagnosticField::TargetOwnedByViewer).status,ChangeStatus::IdentityMismatch);
        rows.clear();
        row(&mut rows,DiagnosticField::AirAmmo,finite_ammo(Some(-1)),finite_ammo(Some(0)),true);
        assert_eq!(rows[0].status,ChangeStatus::Unavailable);
        row(&mut rows,DiagnosticField::AirAmmo,finite_ammo(Some(4)),finite_ammo(Some(3)),true);
        assert_eq!(rows[1].status,ChangeStatus::Changed);
        // No field or comparison status claims that a bomb hit or that a
        // particular receipt caused the observed ownership/ammo change.
    }

    #[test]
    fn l0_09_generic_mechanism_retains_source_and_does_not_invent_delta() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA907);
        let owner=sim.interner.intern("Americans");
        let case=DiagnosticCase::Mechanism{question:MechanismQuestion::Action{
            actor:u64::MAX,action:ActionCheck::MoveCell{cell:(0,0)}}};
        sim.session.set_tick_for_test(10);
        let before={
            let obs=Observation::new(&sim,owner);
            let mut q=Query::new(&obs,&r,QueryBudget::new(64));
            q.diagnostic_sample(context(),case).value.unwrap()
        };
        sim.session.set_tick_for_test(20);
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(64));
        let after=q.diagnostic_sample(context(),case).value.unwrap();
        let DiagnosticDetail::Mechanism{mechanism}=after.detail() else{panic!("generic");};
        assert_eq!(mechanism.value().unwrap().source.tool,ToolId::ActionAdmission);
        let c=q.diagnostic_compare(&before,&after,None).value.unwrap();
        assert_eq!(c.status,CompareStatus::Comparable);
        assert!(!c.typed_delta_supported);
        assert!(c.changes.is_empty());
        assert_eq!(registry::REGISTRY_VERSION,10);
        assert_eq!(registry::all_tools().len(),42);
        assert_eq!(registry::resolve_tool("l0.host.diagnostic_sample").map(|d|d.id),Some(ToolId::DiagnosticSample));
        assert_eq!(registry::resolve_tool("l0.host.diagnostic_compare").map(|d|d.id),Some(ToolId::DiagnosticCompare));
    }
}
