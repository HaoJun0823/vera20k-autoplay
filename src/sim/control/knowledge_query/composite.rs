//! L0-04: bounded read-only interaction/service and native route evidence.
//! No reservations, synthetic passengers, teleport, path search or execution.

use super::{Answer,Coverage,Evidence,Query,ToolId,ActorState,MovementState};
use crate::rules::object_type::ObjectCategory;
use crate::sim::control::observation::CurrentContact;
pub use crate::sim::control::observation::{CargoFacts,AmmoFacts};

/// Actor scope controls whether a new predicate is probed. This is not
/// Board authority, and observed existing links remain available even if
/// hand/team protection or limbo makes a new action inappropriate.
fn probe_actor(a:&ActorState)->bool {
    a.cell.is_some() && a.scope.orderable && !a.scope.excluded_by_hand_or_team
}

#[derive(Debug,Clone)]
pub struct TransportQuote {
    pub passenger: ActorState,
    pub carrier: ActorState,
    pub passenger_size: f64,
    /// Processed type parameters, not free seats. Native CargoTotalSize
    /// uses signed per-passenger truncation, not count * size.
    pub type_passengers: i32,
    pub type_size_limit: f64,
    pub open_topped: bool,
    pub gunner: bool,
    pub can_be_occupied: bool,
    /// None means no retained CargoClass hold, not a garrison vector.
    pub cargo: Option<CargoFacts>,
    /// Own rider's actual relation to the explicitly supplied hull.
    pub linked_to_carrier: bool,
    /// Own cargo list membership; None only if not inspected (budget).
    pub cargo_member: Option<bool>,
    /// Current native gunner selection, never hypothetical passenger loadout.
    pub active_gunner_weapon_id: Option<String>,
    /// Native isolated CanEnterTransport for the cargo branch. None for
    /// a garrison-style carrier, missing current contact or protected rider.
    pub native_can_enter: Option<bool>,
}

#[derive(Debug,Clone)]
pub struct GarrisonQuote {
    pub infantry: ActorState,
    pub building: CurrentContact,
    pub occupier: bool,
    pub assaulter: bool,
    pub can_be_occupied: bool,
    pub can_occupy_fire: bool,
    pub type_max_occupants: u32,
    /// Only an owned building's actual independent occupant vector.
    /// Never substitute CargoClass count or expose foreign occupants.
    pub own_occupant_count: Option<i32>,
    pub linked_to_building: bool,
    pub own_occupant_member: Option<bool>,
    /// Own occupied native reach in cells (not an unoccupied type range).
    pub own_occupied_reach_cells: Option<i32>,
    pub native_can_garrison: Option<bool>,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum DeploymentCheck {
    AtCell{cell:(u16,u16)},
    Repack,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum DeploymentStatus {
    UnsupportedMode,
    NotOrderable,
    UnresolvedConversionType,
    UnsupportedFootprint,
    CellNotObserved,
    ProbeLimit,
    BudgetExhausted,
    PredicateEvaluated,
}

#[derive(Debug,Clone)]
pub struct DeploymentQuote {
    pub actor: ActorState,
    pub check: DeploymentCheck,
    pub deployer: bool,
    pub deploy_fire: bool,
    pub deploys_into: Option<String>,
    pub undeploys_into: Option<String>,
    /// Native conversion corner (AtCell) or spawn origin (Repack).
    pub deploy_origin: Option<(i16,i16)>,
    pub repack_origin: Option<(u16,u16)>,
    pub checked_cells: usize,
    pub status: DeploymentStatus,
    /// AtCell: native placement predicate with only the own maker lifted.
    /// Repack: native player-click runtime predicate (not spawn clearance).
    /// Neither is path, transformation, delivery or command admission.
    pub native_predicate: Option<bool>,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ServiceCheck {
    RepairBay{site:u64},
    AirDock{site:u64},
    TankBunker{site:u64},
}

impl ServiceCheck {
    fn site(self)->u64 {
        match self {Self::RepairBay{site}|Self::AirDock{site}|Self::TankBunker{site}=>site}
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ServiceEvidence {
    RepairBay {
        available_for_actor: bool,
        mutual_contact: bool,
        service_mission_observed: bool,
        native_can_visit: Option<bool>,
    },
    AirDock {
        /// Configured type relation, not a free/assigned landing pad.
        compatible_type: bool,
        /// Native currently retained Dock pointer equals this supplied own
        /// building. None when no ammo/dock state is present.
        retained_dock_matches: Option<bool>,
        /// Raw aircraft-side slot 0 comparison.
        actor_radio_slot0_matches: bool,
        /// Processed NumberOfDocks and the retained building-side radio
        /// slot naming this actor. Not a landing pad reservation/status.
        site_type_docks: i32,
        site_radio_checked: bool,
        site_radio_slot: Option<usize>,
    },
    TankBunker {
        mutual_contact: bool,
        installed: bool,
        native_can_enter: Option<bool>,
    },
}

#[derive(Debug,Clone)]
pub struct ServiceQuote {
    pub actor: ActorState,
    pub site: ActorState,
    pub check: ServiceCheck,
    pub ammo: Option<AmmoFacts>,
    pub parasite_attached: bool,
    pub service: ServiceEvidence,
}

#[derive(Debug,Clone)]
pub struct RoutePrefixQuote {
    pub state: MovementState,
    /// None: no applicable live native Foot route. Some(empty) means no
    /// adjacent words observed, NOT arrival, complete path, or no route.
    pub adjacent_steps: Option<Vec<(u16,u16)>>,
}

impl<'a,'world> Query<'a,'world> {
    /// Own pair only, including a passenger carried in limbo. A current
    /// positive predicate is not a reservation or a successful board event.
    pub fn transport_quote(&mut self,passenger:u64,carrier:u64)->Answer<TransportQuote> {
        let e=Evidence::NativeRead;
        if !self.budget.take(5) {
            return self.answer(ToolId::TransportQuote,e,Coverage::BudgetExhausted,None);
        }
        let (Some(p),Some(c))=(self.obs.own_actor_state(passenger),self.obs.own_actor_state(carrier)) else {
            return self.answer(ToolId::TransportQuote,e,Coverage::Unknown,None);
        };
        if passenger==carrier {
            return self.answer(ToolId::TransportQuote,e,Coverage::Unknown,None);
        }
        let (Some(pt),Some(ct))=(self.obs.object_type(self.rules,p.type_id),self.obs.object_type(self.rules,c.type_id)) else {
            return self.answer(ToolId::TransportQuote,e,Coverage::Unknown,None);
        };
        let mut q=TransportQuote{passenger:p,carrier:c,passenger_size:pt.size,
            type_passengers:ct.passengers,type_size_limit:ct.size_limit,open_topped:ct.open_topped,
            gunner:ct.gunner,can_be_occupied:ct.can_be_occupied,cargo:self.obs.own_cargo_facts(carrier),
            linked_to_carrier:p.inside_transport==Some(carrier),cargo_member:None,
            active_gunner_weapon_id:None,native_can_enter:None};
        // Charge the actual list length before the membership read, even if
        // the element would be found early. Never enumerate IDs to policy.
        if !self.budget.take(q.cargo.map_or(0,|h|h.count as usize)) {
            return self.answer(ToolId::TransportQuote,e,Coverage::BudgetExhausted,Some(q));
        }
        q.cargo_member=self.obs.own_cargo_member(carrier,passenger);
        if ct.gunner && self.obs.current_contact(self.rules,carrier).is_some() {
            q.active_gunner_weapon_id=self.obs.active_gunner_weapon(self.rules,carrier).map(|w|w.id.clone());
        }
        if probe_actor(&p) && p.inside_transport.is_none() && c.cell.is_some() && !ct.can_be_occupied {
            q.native_can_enter=self.obs.own_transport_predicate(self.rules,passenger,carrier);
        }
        self.answer(ToolId::TransportQuote,e,Coverage::Partial,Some(q))
    }

    /// Own infantry and current legally observed structure; a foreign
    /// building may receive a predicate but never its private occupant list.
    pub fn garrison_quote(&mut self,infantry:u64,building:u64)->Answer<GarrisonQuote> {
        let e=Evidence::NativeRead;
        if !self.budget.take(5) {
            return self.answer(ToolId::GarrisonQuote,e,Coverage::BudgetExhausted,None);
        }
        let (Some(a),Some(b))=(self.obs.own_actor_state(infantry),self.obs.current_contact(self.rules,building)) else {
            return self.answer(ToolId::GarrisonQuote,e,Coverage::Unknown,None);
        };
        let (Some(at),Some(bt))=(self.obs.object_type(self.rules,a.type_id),self.obs.object_type(self.rules,b.type_id)) else {
            return self.answer(ToolId::GarrisonQuote,e,Coverage::Unknown,None);
        };
        if at.category!=ObjectCategory::Infantry || bt.category!=ObjectCategory::Building {
            return self.answer(ToolId::GarrisonQuote,e,Coverage::Unknown,None);
        }
        let mut q=GarrisonQuote{infantry:a,building:b,occupier:at.occupier,assaulter:at.assaulter,
            can_be_occupied:bt.can_be_occupied,can_occupy_fire:bt.can_occupy_fire,
            type_max_occupants:bt.max_number_occupants,own_occupant_count:None,
            linked_to_building:a.inside_transport==Some(building),own_occupant_member:None,
            own_occupied_reach_cells:None,native_can_garrison:None};
        if b.own {
            q.own_occupant_count=self.obs.own_occupant_count(building);
            if let Some(count)=q.own_occupant_count.and_then(|n|usize::try_from(n).ok()) {
                if !self.budget.take(count) {
                    return self.answer(ToolId::GarrisonQuote,e,Coverage::BudgetExhausted,Some(q));
                }
                q.own_occupant_member=self.obs.own_occupant_member(building,infantry);
            }
            q.own_occupied_reach_cells=self.obs.observed_occupied_reach(self.rules,building);
        }
        if probe_actor(&a) && a.inside_transport.is_none() {
            q.native_can_garrison=self.obs.current_garrison_predicate(self.rules,infantry,building);
        }
        self.answer(ToolId::GarrisonQuote,e,Coverage::Partial,Some(q))
    }

    /// Current actor type and one explicit conversion question. The site
    /// probe is bounded by visible allocated foundation cells, not a
    /// simulated move or a hidden occupancy search.
    pub fn deployment_quote(&mut self,actor:u64,check:DeploymentCheck)->Answer<DeploymentQuote> {
        let e=Evidence::NativeRead;
        if !self.budget.take(4) {
            return self.answer(ToolId::DeploymentQuote,e,Coverage::BudgetExhausted,None);
        }
        let Some(a)=self.obs.own_actor_state(actor) else {
            return self.answer(ToolId::DeploymentQuote,e,Coverage::Unknown,None);
        };
        let Some(ty)=self.obs.object_type(self.rules,a.type_id) else {
            return self.answer(ToolId::DeploymentQuote,e,Coverage::Unknown,None);
        };
        let mut q=DeploymentQuote{actor:a,check,deployer:ty.deployer,deploy_fire:ty.deploy_fire,
            deploys_into:ty.deploys_into.clone(),undeploys_into:ty.undeploys_into.clone(),
            deploy_origin:None,repack_origin:None,checked_cells:0,
            status:DeploymentStatus::UnsupportedMode,native_predicate:None};
        if !probe_actor(&a) || a.inside_transport.is_some() {
            q.status=DeploymentStatus::NotOrderable;
            return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
        }
        match check {
            DeploymentCheck::AtCell{cell} if ty.category==ObjectCategory::Vehicle => {
                let Some(name)=ty.deploys_into.as_deref() else {
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                };
                let Some(yard)=self.rules.object(name).filter(|t|t.category==ObjectCategory::Building) else {
                    q.status=DeploymentStatus::UnresolvedConversionType;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                };
                // See sites(): reject malformed and excessively large
                // authored geometry rather than iterate indefinitely.
                if !yard.foundation.valid() || cell.0>i16::MAX as u16 || cell.1>i16::MAX as u16 {
                    q.status=DeploymentStatus::UnsupportedFootprint;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                }
                let (w,h)=yard.foundation.dimensions();
                if w>i16::MAX as u16 || h>i16::MAX as u16 {
                    q.status=DeploymentStatus::UnsupportedFootprint;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                }
                let origin=crate::sim::world::deploy_origin(cell,yard);
                q.deploy_origin=Some(origin);
                // A sparse custom foundation need not contain the maker's
                // standing cell; require it independently before probing.
                if !self.obs.visible_real_deploy_cell(cell)
                    || !a.cell.is_some_and(|actual|self.obs.visible_real_deploy_cell(actual)) {
                    q.status=DeploymentStatus::CellNotObserved;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                }
                let bib=(0..w).filter(|_|yard.bib).map(|x|(x as i16,h as i16));
                // Guard every potential footprint cell; hidden/padded cells
                // are never passed to the placement predicate.
                for (dx,dy) in yard.foundation.cell_offsets().chain(bib) {
                    if q.checked_cells>=4096 {
                        q.status=DeploymentStatus::ProbeLimit;
                        return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                    }
                    if !self.budget.take(1) {
                        q.status=DeploymentStatus::BudgetExhausted;
                        return self.answer(ToolId::DeploymentQuote,e,Coverage::BudgetExhausted,Some(q));
                    }
                    q.checked_cells+=1;
                    let x=i32::from(origin.0)+i32::from(dx);
                    let y=i32::from(origin.1)+i32::from(dy);
                    if !(0..=i32::from(i16::MAX)).contains(&x)
                        || !(0..=i32::from(i16::MAX)).contains(&y)
                        || !self.obs.visible_real_deploy_cell((x as u16,y as u16)) {
                        q.status=DeploymentStatus::CellNotObserved;
                        return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                    }
                }
                if q.checked_cells==0 {
                    q.status=DeploymentStatus::UnsupportedFootprint;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                }
                // Pay the second bounded native footprint pass independently.
                if !self.budget.take(q.checked_cells) {
                    q.status=DeploymentStatus::BudgetExhausted;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::BudgetExhausted,Some(q));
                }
                q.native_predicate=self.obs.own_isolated_deploy_placement(self.rules,actor,yard,origin);
                if q.native_predicate.is_some(){q.status=DeploymentStatus::PredicateEvaluated;}
                else{q.status=DeploymentStatus::UnsupportedFootprint;}
            }
            DeploymentCheck::Repack if ty.category==ObjectCategory::Building => {
                let Some(name)=ty.undeploys_into.as_deref() else {
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                };
                if self.rules.object(name).is_none() {
                    q.status=DeploymentStatus::UnresolvedConversionType;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                }
                if !ty.foundation.valid() {
                    q.status=DeploymentStatus::UnsupportedFootprint;
                    return self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q));
                }
                q.repack_origin=self.obs.own_undeploy_origin(self.rules,actor);
                q.native_predicate=Some(self.obs.can_repack_yard(self.rules,actor));
                q.status=DeploymentStatus::PredicateEvaluated;
            }
            _=>{}
        }
        self.answer(ToolId::DeploymentQuote,e,Coverage::Partial,Some(q))
    }

    /// Own actor and explicitly supplied own service building. Compatibility,
    /// current contact and actual service mission are separate facts.
    pub fn service_quote(&mut self,actor:u64,check:ServiceCheck)->Answer<ServiceQuote> {
        let e=Evidence::NativeRead;
        if !self.budget.take(7) {
            return self.answer(ToolId::ServiceQuote,e,Coverage::BudgetExhausted,None);
        }
        let site=check.site();
        let (Some(a),Some(b))=(self.obs.own_actor_state(actor),self.obs.own_actor_state(site)) else {
            return self.answer(ToolId::ServiceQuote,e,Coverage::Unknown,None);
        };
        let (Some(at),Some(bt))=(self.obs.object_type(self.rules,a.type_id),self.obs.object_type(self.rules,b.type_id)) else {
            return self.answer(ToolId::ServiceQuote,e,Coverage::Unknown,None);
        };
        if actor==site || bt.category!=ObjectCategory::Building {
            return self.answer(ToolId::ServiceQuote,e,Coverage::Unknown,None);
        }
        let can_probe=probe_actor(&a) && a.inside_transport.is_none() && b.cell.is_some();
        let mut coverage=Coverage::Partial;
        let service=match check {
            ServiceCheck::RepairBay{..}=>{
                let available_for_actor=self.obs.own_repair_bay_available(self.rules,actor,site);
                let mutual_contact=self.obs.own_repair_contact(self.rules,actor,site);
                ServiceEvidence::RepairBay{available_for_actor,mutual_contact,
                    service_mission_observed:mutual_contact && self.obs.own_repair_service(self.rules,actor),
                    native_can_visit:can_probe.then(||self.obs.can_visit_own_repair_bay(self.rules,actor,site))}
            }
            ServiceCheck::AirDock{..}=>{
                // Explicit candidate, no whole-seat airfield search.
                if at.category!=ObjectCategory::Aircraft {
                    return self.answer(ToolId::ServiceQuote,e,Coverage::Unknown,None);
                }
                let Some((retained_dock_matches,actor_radio_slot0_matches,radio_capacity))=self.obs.own_air_dock_relation(actor,site) else {
                    return self.answer(ToolId::ServiceQuote,e,Coverage::Unknown,None);
                };
                let site_radio_checked=self.budget.take(radio_capacity);
                if !site_radio_checked {coverage=Coverage::BudgetExhausted;}
                ServiceEvidence::AirDock{
                    compatible_type:at.dock.iter().any(|name|name.eq_ignore_ascii_case(&bt.id)),
                    retained_dock_matches,actor_radio_slot0_matches,site_type_docks:bt.number_of_docks,
                    site_radio_checked,site_radio_slot:site_radio_checked
                        .then(||self.obs.own_site_radio_slot(site,actor)).flatten()}
            }
            ServiceCheck::TankBunker{..}=>ServiceEvidence::TankBunker{
                mutual_contact:self.obs.own_bunker_contact(actor,site),
                installed:self.obs.own_tank_bunker(actor)==Some(site),
                native_can_enter:can_probe.then(||self.obs.can_enter_own_bunker(self.rules,actor,site))}
        };
        self.answer(ToolId::ServiceQuote,e,coverage,Some(ServiceQuote{
            actor:a,site:b,check,ammo:self.obs.own_service_ammo(actor),
            parasite_attached:self.obs.has_parasite(actor),service}))
    }

    /// Existing native Foot path window (at most 24 adjacent cells), anchored
    /// to actual position. No new pathfinder; object NavCom remains a pointer.
    pub fn route_prefix(&mut self,actor:u64)->Answer<RoutePrefixQuote> {
        let e=Evidence::NativeRead;
        if !self.budget.take(26) {
            return self.answer(ToolId::RoutePrefix,e,Coverage::BudgetExhausted,None);
        }
        let Some(state)=self.obs.own_movement_state(actor) else {
            return self.answer(ToolId::RoutePrefix,e,Coverage::Unknown,None);
        };
        let own_foot=self.obs.own_actor_state(actor).and_then(|a|self.obs.object_type(self.rules,a.type_id))
            .is_some_and(|ty|matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle));
        let adjacent_steps=(own_foot && state.cell.is_some() && state.navigation.is_some())
            .then(||self.obs.own_route_prefix(actor));
        self.answer(ToolId::RoutePrefix,e,Coverage::Partial,Some(RoutePrefixQuote{state,adjacent_steps}))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use super::super::QueryBudget;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::control::observation::Observation;
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::{MissionId,MissionType};

    fn test_rules()->RuleSet {
        RuleSet::from_ini(&clear_ground_ini(concat!(
            "[InfantryTypes]\n0=RIDER\n1=LARGE\n",
            "[VehicleTypes]\n0=HULL\n1=MAKER\n",
            "[AircraftTypes]\n0=PLANE\n",
            "[BuildingTypes]\n0=POST\n1=YARD\n2=DEPOT\n3=PAD\n",
            "[RIDER]\nStrength=100\nSpeed=4\nSize=1.5\nOccupier=yes\n",
            "[LARGE]\nStrength=100\nSpeed=4\nSize=3\nOccupier=yes\n",
            "[HULL]\nStrength=400\nSpeed=6\nPassengers=3\nSizeLimit=2\nOpenTopped=yes\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[MAKER]\nStrength=400\nSpeed=5\nAmmo=4\nDeploysInto=YARD\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[POST]\nStrength=500\nCanBeOccupied=yes\nMaxNumberOccupants=2\nFoundation=1x1\n",
            "[YARD]\nStrength=500\nFoundation=1x1\nUndeploysInto=MAKER\n",
            "[DEPOT]\nStrength=1000\nFoundation=3x3\nUnitRepair=yes\nNumberImpassableRows=1\n",
            "[PLANE]\nStrength=100\nSpeed=10\nAmmo=4\nLandable=yes\nAirportBound=yes\nDock=PAD\n",
            "Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
            "[PAD]\nStrength=500\nFoundation=1x1\nNumberOfDocks=1\n",
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
        ))).expect("synthetic rules")
    }

    #[test]
    fn l0_04_transport_cargo_size_and_garrison_are_independent() {
        let rules=test_rules();
        let mut sim=rival_arena(&rules,0xA401);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let hull=sim.spawn_object("HULL","Americans",10,10,0,&rules).unwrap();
        let outside=sim.spawn_object("RIDER","Americans",11,10,0,&rules).unwrap();
        let large=sim.spawn_object("LARGE","Americans",12,10,0,&rules).unwrap();
        let enemy=sim.spawn_object("HULL","Russians",20,20,0,&rules).unwrap();
        let post=sim.spawn_object("POST","Americans",15,15,0,&rules).unwrap();
        let foreign=sim.spawn_object("POST","Russians",21,20,0,&rules).unwrap();
        let hidden=sim.spawn_object("POST","Russians",25,25,0,&rules).unwrap();
        let loaded=sim.spawn_object_limbo_at_height("RIDER","Americans",10,10,0,0,&rules).unwrap();
        let garrisoned=sim.spawn_object_limbo_at_height("RIDER","Americans",15,15,0,0,&rules).unwrap();
        sim.substrate.entities.get_mut(hull).unwrap().passenger_role_mut_for_test()
            .cargo_mut().unwrap().board_forced_chain(&[(loaded,1.5)]);
        sim.substrate.entities.get_mut(loaded).unwrap().set_passenger_role_for_test(
            crate::sim::passenger::PassengerRole::boarded_for_test(hull,true));
        // Install the independent native garrison vector and rider link.
        sim.substrate.entities.get_mut(post).unwrap().passenger_role_mut_for_test()
            .set_occupants_for_test(vec![garrisoned],0);
        sim.substrate.entities.get_mut(garrisoned).unwrap().passenger_role_mut_for_test()
            .set_inside_transport(post,false);
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(10,10),(11,10),(12,10),(15,15),(20,20),(21,20)] {
            sim.fog.mark_visible_for_owner(owner,x,y);
        }
        let before=sim.state_hash();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(256));
        let cargo=q.transport_quote(loaded,hull).value.unwrap();
        assert!(cargo.linked_to_carrier);
        assert_eq!(cargo.cargo_member,Some(true));
        assert_eq!(cargo.cargo.unwrap().count,1);
        assert_eq!(cargo.cargo.unwrap().total_size,1); // native fractional truncation
        assert_eq!(cargo.passenger.cell,None);
        assert_eq!(cargo.native_can_enter,None);
        let try_board=q.transport_quote(outside,hull).value.unwrap();
        assert_eq!(try_board.passenger_size,1.5);
        assert_eq!(try_board.type_size_limit,2.0);
        assert_eq!(try_board.cargo_member,Some(false));
        assert_eq!(try_board.native_can_enter,Some(true));
        assert_eq!(try_board.native_can_enter,Some(sim.can_enter_transport(&rules,outside,hull)));
        assert_eq!(q.transport_quote(large,hull).value.unwrap().native_can_enter,Some(false));
        assert!(q.transport_quote(outside,enemy).value.is_none()); // visible foreign hold
        let g=q.garrison_quote(garrisoned,post).value.unwrap();
        assert_eq!(g.own_occupant_count,Some(1));
        assert_eq!(g.own_occupant_member,Some(true));
        assert!(g.linked_to_building);
        assert_eq!(g.native_can_garrison,None);
        let not_cargo=q.transport_quote(garrisoned,post).value.unwrap();
        assert!(not_cargo.linked_to_carrier);
        assert_eq!(not_cargo.cargo_member,Some(false));
        assert_eq!(not_cargo.native_can_enter,None);
        assert_eq!(q.garrison_quote(outside,post).value.unwrap().native_can_garrison,Some(true));
        let g=q.garrison_quote(outside,foreign).value.unwrap();
        assert_eq!(g.own_occupant_count,None);
        assert_eq!(g.own_occupant_member,None);
        assert!(q.garrison_quote(outside,hidden).value.is_none());
        let mut small=Query::new(&obs,&rules,QueryBudget::new(5));
        let answer=small.transport_quote(loaded,hull);
        assert_eq!(answer.coverage,Coverage::BudgetExhausted);
        assert_eq!(answer.value.unwrap().cargo_member,None);
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn l0_04_deployment_uses_visible_footprint_and_native_origin() {
        let rules=test_rules();
        let mut sim=rival_arena(&rules,0xA402);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let maker=sim.spawn_object("MAKER","Americans",10,10,0,&rules).unwrap();
        let yard=sim.spawn_object("YARD","Americans",22,22,0,&rules).unwrap();
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for y in 17..=23 {for x in 17..=23 {sim.fog.mark_visible_for_owner(owner,x,y);}}
        sim.fog.mark_visible_for_owner(owner,10,10);
        let before=sim.state_hash();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(256));
        let ty=rules.object("YARD").unwrap();
        let at=q.deployment_quote(maker,DeploymentCheck::AtCell{cell:(18,18)}).value.unwrap();
        assert_eq!(at.status,DeploymentStatus::PredicateEvaluated);
        assert_eq!(at.deploy_origin,Some(crate::sim::world::deploy_origin((18,18),ty)));
        assert_eq!(at.native_predicate,Some(true));
        let blocked=q.deployment_quote(maker,DeploymentCheck::AtCell{cell:(22,22)}).value.unwrap();
        assert_eq!(blocked.native_predicate,Some(false));
        let fog=q.deployment_quote(maker,DeploymentCheck::AtCell{cell:(28,28)}).value.unwrap();
        assert_eq!(fog.status,DeploymentStatus::CellNotObserved);
        assert_eq!(fog.native_predicate,None);
        let packed=q.deployment_quote(yard,DeploymentCheck::Repack).value.unwrap();
        assert_eq!(packed.native_predicate,Some(obs.can_repack_yard(&rules,yard)));
        assert_eq!(packed.repack_origin,obs.own_undeploy_origin(&rules,yard));
        let mut limited=Query::new(&obs,&rules,QueryBudget::new(4));
        let answer=limited.deployment_quote(maker,DeploymentCheck::AtCell{cell:(18,18)});
        assert_eq!(answer.coverage,Coverage::BudgetExhausted);
        assert_eq!(answer.value.unwrap().native_predicate,None);
        assert_eq!(sim.state_hash(),before);
        assert_eq!(at.native_predicate,Some(obs.deploy_admits_at(&rules,maker,ty,(18,18))));
    }

    #[test]
    fn l0_04_service_contact_is_not_service_and_route_anchor_is_current() {
        let rules=test_rules();
        let mut sim=rival_arena(&rules,0xA403);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let actor=sim.spawn_object("MAKER","Americans",8,8,0,&rules).unwrap();
        let depot=sim.spawn_object("DEPOT","Americans",14,14,0,&rules).unwrap();
        let foreign=sim.spawn_object("DEPOT","Russians",24,24,0,&rules).unwrap();
        let pad=sim.spawn_object("PAD","Americans",18,18,0,&rules).unwrap();
        let plane=sim.spawn_object_limbo_at_height("PLANE","Americans",18,18,0,0,&rules).unwrap();
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(8,8),(14,14),(24,24),(18,18)] {sim.fog.mark_visible_for_owner(owner,x,y);}
        {
            let entity=sim.substrate.entities.get_mut(actor).unwrap();
            entity.navigation.set_nav_com_for_test(Some(NavTargetRef::cell(10,8)));
            // Retained reference is deliberately not the mover's actual cell.
            entity.navigation.path_replay_mut_for_test().install((10,10),&[(11,10),(12,10)],0);
            entity.seldom.radio_contacts.set_slot(0,depot);
            sim.substrate.entities.get_mut(depot).unwrap().seldom.radio_contacts.set_slot(0,actor);
        }
        {
            let before=sim.state_hash();
            let obs=Observation::new(&sim,owner);
            let mut q=Query::new(&obs,&rules,QueryBudget::new(256));
            let repair=q.service_quote(actor,ServiceCheck::RepairBay{site:depot}).value.unwrap();
            let ServiceEvidence::RepairBay{mutual_contact,service_mission_observed,..}=repair.service
                else{panic!("repair evidence")};
            assert!(mutual_contact);
            assert!(!service_mission_observed);
            assert!(q.service_quote(actor,ServiceCheck::RepairBay{site:foreign}).value.is_none());
            let dock=q.service_quote(plane,ServiceCheck::AirDock{site:pad}).value.unwrap();
            let ServiceEvidence::AirDock{compatible_type,retained_dock_matches,
                site_radio_checked,site_radio_slot,..}=dock.service
                else{panic!("air dock evidence")};
            assert!(compatible_type);
            assert_eq!(retained_dock_matches,Some(false));
            assert!(site_radio_checked);
            assert_eq!(site_radio_slot,None);
            assert_eq!(dock.ammo,Some(AmmoFacts{current:4,stored_max:4}));
            let route=q.route_prefix(actor).value.unwrap();
            assert_eq!(route.state.cell,Some((8,8)));
            assert_eq!(route.adjacent_steps,Some(vec![(9,8),(10,8)]));
            assert_eq!(sim.state_hash(),before);
        }
        sim.substrate.entities.mission_mut(depot).unwrap()
            .assign_transition(MissionId::from_known(MissionType::Repair),0);
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(10));
        let repair=q.service_quote(actor,ServiceCheck::RepairBay{site:depot}).value.unwrap();
        assert!(matches!(repair.service,ServiceEvidence::RepairBay{
            mutual_contact:true,service_mission_observed:true,..}));
        assert_eq!(q.route_prefix(actor).coverage,Coverage::BudgetExhausted);
    }
}
