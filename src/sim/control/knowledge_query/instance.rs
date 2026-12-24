//! L0-02: owned instance facts and bounded native predicate explanations.
//! No command, task reservation, rank arbitration, pathfinding or hidden
//! object dereference. A satisfied predicate is NOT board/Host admission.

use super::{Answer, Coverage, EffectiveWeapons, Evidence, Knowledge, Query, ToolId};
use crate::rules::ai_knowledge::CapabilityProfile;
use crate::sim::combat::fire_error::FireError;
pub use crate::sim::control::observation::{
    ActorState, NativeMissionState, NativeOrderScope, MovementState, WeaponCycle,
};

/// Static rule potential and the separately observed live actor. A compiled
/// profile is used, not a fresh type/warhead scan for every Actor.
#[derive(Debug, Clone)]
pub struct InstanceCapability<'k> {
    pub actor: ActorState,
    /// None if the key or effective rule identity does not match.
    pub profile: Option<&'k CapabilityProfile>,
    /// None means profile query not attempted.
    pub profile_coverage: Option<Coverage>,
    pub elite: bool,
    /// None when the actor's type cannot be resolved; false is not unknown.
    pub control_immune: Option<bool>,
    /// None or partial records do not prove the Actor has no weapon.
    pub weapons: Option<EffectiveWeapons>,
    /// Preserve coverage from the nested weapon query independently.
    pub weapon_coverage: Option<Coverage>,
}

/// This enumerates only predicates with a named existing native owner.
/// EnterTransport is restricted to an own carrier. BuildingInteraction is
/// intentionally not called Capture: CanTakeBuilding also covers repair,
/// damage, infiltration and certain occupation cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionCheck {
    MoveCell { cell: (u16,u16) },
    AttackObject { target:u64 },
    EnterTransport { carrier:u64 },
    Garrison { building:u64 },
    BuildingInteraction { building:u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckOutcome {
    /// The specific checked native predicate was satisfied. Not authority.
    Satisfied,
    /// The specific checked predicate rejected this input.
    Rejected,
    /// An instantaneous fire condition is not satisfied now; no promise it clears.
    Deferred,
    /// We can see necessary facts, but no complete native check was made.
    PreconditionsOnly,
    /// Missing or out-of-scope evidence prevents a native conclusion.
    Unknown,
    /// The actor's preconditions prevented evaluating the requested predicate.
    NotEvaluated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckReason {
    NativePredicateTrue,
    NativePredicateFalse,
    NativeFireError(FireError),
    NativeFireUnavailable,
    ActorNotOrderable,
    ActorOutsideControlScope,
    TargetNotObserved,
    CarrierNotOwn,
    CellOutsidePlayfield,
    CellNotVisible,
    VisibleCellOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmissionQuote {
    pub actor: u64,
    pub action: ActionCheck,
    pub scope: NativeOrderScope,
    pub outcome: CheckOutcome,
    pub reason: CheckReason,
    /// Exact original native GetFireError result, without/with range. None
    /// means not evaluated or unavailable; never silently treated as Ok.
    pub without_range: Option<FireError>,
    pub with_range: Option<FireError>,
}

fn fire_outcome(without_range:Option<FireError>, with_range:Option<FireError>)
    -> (CheckOutcome, CheckReason) {
    use CheckOutcome::*;
    // Certain rule rejection from either actual native question remains
    // rejection. Otherwise retain the instantaneous error before testing
    // the range result; an absent result is not a positive witness.
    for result in [without_range,with_range] {
        if let Some(error @ (FireError::Illegal | FireError::Cant)) = result {
            return (Rejected,CheckReason::NativeFireError(error));
        }
    }
    match (without_range,with_range) {
        (Some(FireError::Ok),Some(FireError::Ok)) =>
            (Satisfied,CheckReason::NativePredicateTrue),
        (None,_) | (_,None) => (Unknown,CheckReason::NativeFireUnavailable),
        (Some(FireError::Ok),Some(error)) | (Some(error),_) =>
            (Deferred,CheckReason::NativeFireError(error)),
    }
}

impl<'a,'world> Query<'a,'world> {
    /// Own object facts including limbo/managed or manually protected objects.
    /// Never follows a transport or target pointer into another actor's state.
    pub fn actor_state(&mut self,actor:u64) -> Answer<ActorState> {
        let e=Evidence::NativeRead;
        if !self.budget.take(1) {
            return self.answer(ToolId::ActorState,e,Coverage::BudgetExhausted,None);
        }
        let Some(state)=self.obs.own_actor_state(actor) else {
            return self.answer(ToolId::ActorState,e,Coverage::Unknown,None);
        };
        let coverage=if state.health.is_some() && state.in_limbo.is_some()
            && state.mission.is_some() {Coverage::Complete}else{Coverage::Partial};
        self.answer(ToolId::ActorState,e,coverage,Some(state))
    }

    /// Owned instance only. Borrow static compiled profile after the existing
    /// rule-identity check, then read the actual weapon alternatives. The
    /// complete combination of passengers, deployment, spawned weapons,
    /// effects etc. is deliberately not claimed.
    pub fn instance_capability<'k>(&mut self,actor:u64,knowledge:&'k Knowledge)
        -> Answer<InstanceCapability<'k>> {
        let e=Evidence::NativeRead;
        // Bound the own snapshot, type resolution, rank and immunity reads.
        if !self.budget.take(4) {
            return self.answer(ToolId::InstanceCapability,e,Coverage::BudgetExhausted,None);
        }
        let Some(state)=self.obs.own_actor_state(actor) else {
            return self.answer(ToolId::InstanceCapability,e,Coverage::Unknown,None);
        };
        let ty=self.obs.object_type(self.rules,state.type_id);
        // Keep fact and model channels separate. No type scan after a failed
        // budget charge. The native immunity accessor is an own-instance fact.
        let mut value=InstanceCapability{actor:state,profile:None,profile_coverage:None,
            elite:self.obs.own_elite(actor),
            control_immune:ty.map(|_| self.obs.own_control_immune(self.rules,actor)),
            weapons:None,weapon_coverage:None};
        if let Some(ty)=ty {
            let rule_answer=self.describe(knowledge,&ty.id);
            value.profile_coverage=Some(rule_answer.coverage);
            if rule_answer.coverage==Coverage::BudgetExhausted {
                return self.answer(ToolId::InstanceCapability,e,Coverage::BudgetExhausted,Some(value));
            }
            value.profile=rule_answer.value.filter(|profile|profile.category==ty.category);
            if value.profile.is_none() {value.profile_coverage=Some(Coverage::Unknown);}
            else if value.profile.is_some_and(|p|p.unknown_weapon_records>0) {
                value.profile_coverage=Some(Coverage::Partial);
            }
        } else { value.profile_coverage=Some(Coverage::Unknown); }
        let weapons=self.effective_weapons(actor);
        value.weapon_coverage=Some(weapons.coverage);
        value.weapons=weapons.value;
        let coverage=if weapons.coverage==Coverage::BudgetExhausted {
            Coverage::BudgetExhausted
        }else{
            // This quote is intentionally a limited composite, even when the
            // shape and currently exposed weapon records are complete.
            Coverage::Partial
        };
        self.answer(ToolId::InstanceCapability,e,coverage,Some(value))
    }

    /// Current owned core countdown, ammo and target pointer. TimerReady is
    /// not native FireError::Ok, a projectile receipt or a burst-completion
    /// estimate; spawned/multiweapon/aircraft service cycles stay unmodeled.
    pub fn weapon_cycle(&mut self,actor:u64)->Answer<WeaponCycle> {
        let e=Evidence::NativeRead;
        if !self.budget.take(1) {
            return self.answer(ToolId::WeaponCycle,e,Coverage::BudgetExhausted,None);
        }
        let Some(cycle)=self.obs.own_weapon_cycle(actor) else {
            return self.answer(ToolId::WeaponCycle,e,Coverage::Unknown,None);
        };
        self.answer(ToolId::WeaponCycle,e,Coverage::Partial,Some(cycle))
    }

    /// Current native task/nav pointers; a cell destination is not evidence
    /// of movement progress, and no destination does not prove arrival.
    pub fn movement_state(&mut self,actor:u64)->Answer<MovementState> {
        let e=Evidence::NativeRead;
        if !self.budget.take(1) {
            return self.answer(ToolId::MovementState,e,Coverage::BudgetExhausted,None);
        }
        let Some(state)=self.obs.own_movement_state(actor) else {
            return self.answer(ToolId::MovementState,e,Coverage::Unknown,None);
        };
        let coverage=if state.mission.is_some() && state.has_fire_target.is_some()
            && state.locomotor_is_moving.is_some() {
            Coverage::Complete
        }else{Coverage::Partial};
        self.answer(ToolId::MovementState,e,coverage,Some(state))
    }

    /// Bounded selected checks, not a copy of Board or L3 policy admission.
    /// Action-specific scope, leases, arbitration, command execution and
    /// future reachability remain with the existing owners. A paid call with
    /// a missing/hidden target returns Unknown without probing it natively.
    pub fn action_admission(&mut self,actor:u64,action:ActionCheck)
        ->Answer<AdmissionQuote> {
        let e=Evidence::NativeRead;
        // Fixed upper allowance: own snapshot, own and target contacts,
        // up to two native predicates. No admission is inferred from payment.
        if !self.budget.take(5) {
            return self.answer(ToolId::ActionAdmission,e,Coverage::BudgetExhausted,None);
        }
        let Some(state)=self.obs.own_actor_state(actor) else {
            return self.answer(ToolId::ActionAdmission,e,Coverage::Unknown,None);
        };
        let quote=|outcome,reason,without_range,with_range|AdmissionQuote{
            actor,action,scope:state.scope,outcome,reason,without_range,with_range};
        use CheckOutcome::*;
        use CheckReason::*;
        if !state.scope.orderable || state.cell.is_none() {
            return self.answer(ToolId::ActionAdmission,e,Coverage::Partial,
                Some(quote(NotEvaluated,ActorNotOrderable,None,None)));
        }
        if state.scope.excluded_by_hand_or_team {
            return self.answer(ToolId::ActionAdmission,e,Coverage::Partial,
                Some(quote(NotEvaluated,ActorOutsideControlScope,None,None)));
        }
        let result=match action {
            ActionCheck::MoveCell{cell:(x,y)} => {
                // Do not run zone/path queries on hidden dynamic terrain.
                // Being inside the map is only a necessary condition.
                if !self.obs.is_cell_in_playfield(x,y) {
                    quote(Rejected,CellOutsidePlayfield,None,None)
                } else if !self.obs.is_cell_visible(x,y) {
                    quote(Unknown,CellNotVisible,None,None)
                } else {quote(PreconditionsOnly,VisibleCellOnly,None,None)}
            }
            ActionCheck::AttackObject{target} => {
                // The accessor validates current legal target contact before
                // native fire evaluation, including disguise and cloak.
                match self.obs.own_fire_predicates(self.rules,actor,target) {
                    None=>quote(Unknown,TargetNotObserved,None,None),
                    Some((without,with))=>{
                        let (outcome,reason)=fire_outcome(without,with);
                        quote(outcome,reason,without,with)
                    }
                }
            }
            ActionCheck::EnterTransport{carrier} |
            ActionCheck::Garrison{building:carrier} |
            ActionCheck::BuildingInteraction{building:carrier} => {
                let Some(contact)=self.obs.current_contact(self.rules,carrier) else {
                    return self.answer(ToolId::ActionAdmission,e,Coverage::Partial,
                        Some(quote(Unknown,TargetNotObserved,None,None)));
                };
                // Do not compute private capacity of a foreign carrier.
                if matches!(action,ActionCheck::EnterTransport{..}) && !contact.own {
                    return self.answer(ToolId::ActionAdmission,e,Coverage::Partial,
                        Some(quote(Unknown,CarrierNotOwn,None,None)));
                }
                let admitted=match action {
                    ActionCheck::EnterTransport{..} =>
                        self.obs.can_enter_transport(self.rules,actor,carrier),
                    ActionCheck::Garrison{..} =>
                        self.obs.can_garrison(self.rules,actor,carrier),
                    ActionCheck::BuildingInteraction{..} =>
                        self.obs.can_take_building(self.rules,actor,carrier),
                    _=>unreachable!("outer action pattern"),
                };
                if admitted {quote(Satisfied,NativePredicateTrue,None,None)}
                else {quote(Rejected,NativePredicateFalse,None,None)}
            }
        };
        let coverage=match result.outcome {
            Satisfied|Rejected|Deferred if matches!(action,ActionCheck::AttackObject{..})
                && (result.without_range.is_none()||result.with_range.is_none())=>Coverage::Partial,
            Satisfied|Rejected|Deferred=>Coverage::Complete,
            Unknown|PreconditionsOnly|NotEvaluated=>Coverage::Partial,
        };
        self.answer(ToolId::ActionAdmission,e,coverage,Some(result))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::unit_role::RoleTable;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::control::observation::Observation;
    use super::super::{Contact,QueryBudget};

    fn test_rules()->RuleSet {
        RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\nPrimary=Gun\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[Gun]\nDamage=30\nROF=20\nRange=6\nWarhead=Hit\nProjectile=Bullet\n[Bullet]\nAG=yes\nAA=no\nInviso=yes\n[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).expect("synthetic rules")
    }

    #[test]
    fn l0_02_instance_owned_facts_and_fog_boundary() {
        let rules=test_rules();
        let knowledge=Knowledge::compile(&rules,&RoleTable::build(&rules));
        let mut sim=rival_arena(&rules,0xA202);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let actor=sim.spawn_object("TANK","Americans",10,10,255,&rules).unwrap();
        let enemy=sim.spawn_object("TANK","Russians",20,20,255,&rules).unwrap();
        // Deliberately distinct current/queued slots and a retained native
        // nav pointer: the L0 snapshot should not collapse them into Move.
        use crate::sim::mission::{MissionId,MissionType};
        use crate::sim::components::NavTargetRef;
        let guard=MissionId::from_known(MissionType::Guard);
        let move_mission=MissionId::from_known(MissionType::Move);
        let mission=sim.substrate.entities.mission_mut(actor).unwrap();
        mission.assign_transition(guard,0);
        mission.write_queue_and_clear_b8(move_mission);
        let entity=sim.substrate.entities.get_mut(actor).unwrap();
        entity.navigation.set_nav_com_for_test(Some(NavTargetRef::cell(11,10)));
        let burst_index=entity.seldom.weapon_burst.advance();
        let frame=sim.session().binary_frame() as i32;
        sim.substrate.entities.rearm_timer_mut(actor).unwrap().start(frame,10);
        sim.fog=crate::sim::vision::FogState::new(32,32);
        sim.fog.mark_visible_for_owner(owner,10,10);
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
        let a=q.actor_state(actor);
        assert_eq!(a.tool,ToolId::ActorState);
        let state=a.value.expect("own fact");
        assert_eq!(state.cell,Some((10,10)));
        assert!(state.scope.orderable);
        assert!(state.health.is_some());
        let movement=q.movement_state(actor).value.expect("owned movement");
        assert_eq!(movement.cell,state.cell);
        assert_eq!(movement.mission,state.mission);
        let mission=movement.mission.expect("native mission slots");
        assert_eq!(mission.current,guard);
        assert_eq!(mission.queued,move_mission);
        assert_eq!(movement.navigation,Some(NavTargetRef::cell(11,10)));
        assert_eq!(movement.locomotor_is_moving,
            crate::sim::movement::motion_query::is_moving(sim.entities().get(actor).unwrap()));
        let cycle=q.weapon_cycle(actor);
        assert_eq!(cycle.tool,ToolId::WeaponCycle);
        let cycle=cycle.value.expect("owned native core");
        assert_eq!(cycle.timer_ready,cycle.remaining_ticks==0);
        assert_eq!(cycle.remaining_ticks,10);
        assert_eq!(cycle.rearm_duration,10);
        assert_eq!(cycle.burst_index,burst_index);
        let cap=q.instance_capability(actor,&knowledge);
        assert_eq!(cap.tool,ToolId::InstanceCapability);
        assert_eq!(cap.coverage,Coverage::Partial);
        let cap=cap.value.expect("own instance");
        assert!(cap.profile.is_some());
        assert!(cap.profile_coverage.is_some());
        assert!(cap.weapons.is_some());
        assert!(cap.weapon_coverage.is_some());

        // Missing and hidden enemy identities do not reveal raw actor facts.
        for other in [enemy,u64::MAX] {
            assert_eq!(q.actor_state(other).coverage,Coverage::Unknown);
            assert!(q.movement_state(other).value.is_none());
            assert!(q.weapon_cycle(other).value.is_none());
            assert!(q.instance_capability(other,&knowledge).value.is_none());
            let denied=q.action_admission(actor,ActionCheck::AttackObject{target:other});
            assert_eq!(denied.coverage,Coverage::Partial);
            let denied=denied.value.expect("known own actor; unknown target");
            assert_eq!(denied.outcome,CheckOutcome::Unknown);
            assert_eq!(denied.reason,CheckReason::TargetNotObserved);
            assert_eq!(denied.without_range,None);
            assert_eq!(denied.with_range,None);
        }
        let move_quote=q.action_admission(actor,ActionCheck::MoveCell{cell:(10,10)})
            .value.unwrap();
        assert_eq!(move_quote.outcome,CheckOutcome::PreconditionsOnly);
        assert_eq!(move_quote.reason,CheckReason::VisibleCellOnly);

        let groups=std::collections::BTreeSet::from([actor]);
        let hand=Observation::new(&sim,owner).with_player_groups(&groups);
        let mut hand_query=Query::new(&hand,&rules,QueryBudget::new(5));
        let hand_check=hand_query.action_admission(actor,ActionCheck::AttackObject{target:enemy})
            .value.expect("own protected actor");
        assert_eq!(hand_check.outcome,CheckOutcome::NotEvaluated);
        assert_eq!(hand_check.reason,CheckReason::ActorOutsideControlScope);
        assert!(hand_check.scope.excluded_by_hand_or_team);
        assert_eq!(hand_check.without_range,None);

        // Current enemy contact is a public fact, not access to its mission,
        // ammo or navigation even after it becomes visible.
        sim.fog.mark_visible_for_owner(owner,20,20);
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(32));
        assert!(matches!(q.contact(None,enemy).value,Some(Contact::Current(_))));
        assert!(q.actor_state(enemy).value.is_none());
        assert!(q.weapon_cycle(enemy).value.is_none());
        assert!(q.movement_state(enemy).value.is_none());
        let check=q.action_admission(actor,ActionCheck::AttackObject{target:enemy});
        assert_eq!(check.tool,ToolId::ActionAdmission);
        assert!(check.value.is_some());
    }

    #[test]
    fn l0_02_instance_budget_and_outer_identity() {
        let rules=test_rules();
        let knowledge=Knowledge::compile(&rules,&RoleTable::build(&rules));
        let mut sim=rival_arena(&rules,0xA203);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let actor=sim.spawn_object("TANK","Americans",10,10,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(0));
        assert_eq!(q.actor_state(actor).tool,ToolId::ActorState);
        assert_eq!(q.weapon_cycle(actor).coverage,Coverage::BudgetExhausted);
        assert_eq!(q.movement_state(actor).coverage,Coverage::BudgetExhausted);
        assert_eq!(q.instance_capability(actor,&knowledge).coverage,Coverage::BudgetExhausted);
        assert_eq!(q.action_admission(actor,ActionCheck::MoveCell{cell:(10,10)}).coverage,
            Coverage::BudgetExhausted);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(4));
        let partial=q.instance_capability(actor,&knowledge);
        assert_eq!(partial.tool,ToolId::InstanceCapability);
        assert_eq!(partial.coverage,Coverage::BudgetExhausted);
        let value=partial.value.expect("owned actor observed before budget exhaustion");
        assert!(value.profile.is_none());
        assert_eq!(value.profile_coverage,Some(Coverage::BudgetExhausted));
        assert!(value.weapons.is_none());
        assert_eq!(value.weapon_coverage,None);
        assert_eq!(q.remaining(),0);
    }

    #[test]
    fn l0_02_fire_error_never_mistakes_unknown_or_rearm_for_admission() {
        use FireError::*;
        assert_eq!(fire_outcome(Some(Ok),Some(Ok)),(CheckOutcome::Satisfied,CheckReason::NativePredicateTrue));
        assert_eq!(fire_outcome(Some(Ok),None).0,CheckOutcome::Unknown);
        assert_eq!(fire_outcome(None,Some(Ok)).0,CheckOutcome::Unknown);
        assert_eq!(fire_outcome(Some(Illegal),Some(Range)).0,CheckOutcome::Rejected);
        assert_eq!(fire_outcome(Some(Ok),Some(Cant)).0,CheckOutcome::Rejected);
        for error in [Ammo,Facing,Rearm,Rotating,Moving,Range,Cloaked,Busy,MustDeploy] {
            assert_eq!(fire_outcome(Some(Ok),Some(error)),(CheckOutcome::Deferred,CheckReason::NativeFireError(error)));
        }
    }
}
